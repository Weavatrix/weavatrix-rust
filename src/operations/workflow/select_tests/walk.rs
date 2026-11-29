//! The reverse dependency walk from a changed file, optionally refusing to
//! walk through the files that hold a dispatch hub.

use crate::engine::RepositoryState;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use weavatrix_graph::{GraphView, NodeIndex, NodeKind};

/// What one reverse walk reached: every file with its distance from the
/// changed file, and the bounds that cut the walk.
pub(super) struct Reached {
    pub labels: BTreeMap<String, u64>,
    pub cuts: BTreeSet<&'static str>,
}

/// Bounds of one walk: hops, nodes beyond the seed, and the files it reaches
/// but never walks through.
pub(super) struct Bounds<'a> {
    pub depth: u64,
    pub max_nodes: usize,
    pub blocked: &'a BTreeSet<String>,
}

/// Walks incoming coupling edges from the file node of `file`, the walk
/// `get_dependents` runs for a file id. A blocked file is reached but not
/// walked through; a repository or package node never conducts the walk.
/// `None` when the graph has no file node for `file`.
pub(super) fn reverse(state: &RepositoryState, file: &str, bounds: &Bounds) -> Option<Reached> {
    let graph = state.graph();
    let seed = graph
        .nodes()
        .iter()
        .position(|node| node.kind == NodeKind::File && node.label == file)
        .and_then(|slot| u32::try_from(slot).ok())
        .map(NodeIndex::new)?;
    let relations = crate::operations::graph::coupling_relations();
    let max_seen = bounds.max_nodes.saturating_add(1);
    let max_work = max_seen.saturating_mul(32).max(64);
    let mut distance = BTreeMap::from([(seed, 0_u64)]);
    let mut queue = VecDeque::from([seed]);
    let mut cuts = BTreeSet::new();
    let mut work = 0_usize;
    while let Some(node) = queue.pop_front() {
        let depth = distance[&node];
        let kept = graph.incoming_edges(node).filter(|edge| {
            graph
                .edge_at(*edge)
                .is_some_and(|edge| relations.contains(edge.kind.as_str()))
        });
        if depth >= bounds.depth {
            if kept.count() > 0 {
                cuts.insert("max_depth");
            }
            continue;
        }
        if depth > 0 && conducts_nothing(state, node, bounds.blocked) {
            continue;
        }
        for edge in kept.collect::<Vec<_>>() {
            if work >= max_work {
                cuts.insert("max_work");
                break;
            }
            work += 1;
            let Some(caller) = graph
                .edge_endpoints(edge)
                .map(weavatrix_graph::EdgeEndpoints::source)
            else {
                continue;
            };
            if distance.contains_key(&caller) {
                continue;
            }
            if distance.len() >= max_seen {
                cuts.insert("max_nodes");
                continue;
            }
            distance.insert(caller, depth + 1);
            queue.push_back(caller);
        }
    }
    let labels = distance
        .into_iter()
        .filter(|(index, _)| *index != seed)
        .filter_map(|(index, hops)| {
            let node = graph.node_at(index)?;
            (node.kind == NodeKind::File).then(|| (node.label.clone(), hops))
        })
        .collect();
    Some(Reached { labels, cuts })
}

/// Structural hubs (the repository and package nodes) and blocked files are
/// endpoints of a walk, never a way through it.
fn conducts_nothing(state: &RepositoryState, node: NodeIndex, blocked: &BTreeSet<String>) -> bool {
    state.graph().node_at(node).is_some_and(|node| {
        matches!(node.kind, NodeKind::Repository | NodeKind::Package)
            || (node.kind == NodeKind::File && blocked.contains(&node.label))
    })
}
