use super::handler::Resolution;
use super::lookup::is_structural;
use crate::engine::RepositoryState;
use crate::operations::arg_u64;
use blazingly_json::{Value, json};
use std::collections::BTreeSet;
use weavatrix_graph::{EdgeIndex, EdgeKind, GraphView, NodeIndex, NodeKind};

/// The bounded walk: rows, edges between them, and how many reachable nodes
/// the cap left out.
pub(super) struct Walk {
    pub ordered: Vec<NodeIndex>,
    pub edges: BTreeSet<EdgeIndex>,
    seen: BTreeSet<NodeIndex>,
    skipped: BTreeSet<NodeIndex>,
}

impl Walk {
    pub(super) fn omitted(&self) -> usize {
        self.skipped.len()
    }

    fn push(&mut self, index: NodeIndex, max_nodes: usize) -> bool {
        if self.seen.contains(&index) {
            return false;
        }
        if self.ordered.len() >= max_nodes {
            self.skipped.insert(index);
            return false;
        }
        self.seen.insert(index);
        self.ordered.push(index);
        true
    }
}

/// The outgoing call graph of the resolved handler, breadth first, so rows
/// are ranked by call distance from it: the endpoint, the handler, its direct
/// callees (then the calls of an inline handler and the middleware), then
/// each further hop. An unresolved handler shows only where the route was
/// registered.
pub(super) fn execution_path(
    state: &RepositoryState,
    endpoint: NodeIndex,
    resolution: &Resolution,
    sources: &[NodeIndex],
    (max_depth, max_nodes): (usize, usize),
) -> Walk {
    let mut walk = Walk {
        ordered: vec![endpoint],
        edges: BTreeSet::new(),
        seen: BTreeSet::from([endpoint]),
        skipped: BTreeSet::new(),
    };
    if !resolution.is_resolved() {
        for source in sources {
            walk.push(*source, max_nodes);
        }
        retain_expose_edges(state, endpoint, &walk.ordered, &mut walk.edges);
        return walk;
    }
    let mut frontier = Vec::new();
    for handler in &resolution.handlers {
        if walk.push(*handler, max_nodes) {
            frontier.push(*handler);
        }
    }
    walk.edges.extend(resolution.exposes.iter().copied());
    for depth in 0..max_depth {
        let mut next = Vec::new();
        for node in &frontier {
            expand(state, *node, &mut walk, &mut next, max_nodes);
        }
        if depth == 0 {
            for seed in resolution.inline_calls.iter().chain(&resolution.middleware) {
                if walk.push(*seed, max_nodes) {
                    next.push(*seed);
                }
            }
        }
        if next.is_empty() {
            break;
        }
        frontier = next;
    }
    walk
}

fn expand(
    state: &RepositoryState,
    node: NodeIndex,
    walk: &mut Walk,
    next: &mut Vec<NodeIndex>,
    max_nodes: usize,
) {
    // Callees in the order the body calls them.
    let mut calls = state
        .graph()
        .outgoing_edges(node)
        .filter_map(|edge| Some((edge, state.graph().edge_at(edge)?)))
        .filter(|(_, item)| item.kind == EdgeKind::Calls)
        .collect::<Vec<_>>();
    calls.sort_by_key(|(edge, item)| {
        let at = item.provenance.span.as_ref();
        (at.map(|span| (span.start.line, span.start.column)), *edge)
    });
    for (edge, item) in calls {
        let Some(target) = state.graph().node_index(item.target.as_str()) else {
            continue;
        };
        if state
            .graph()
            .node_at(target)
            .is_none_or(|target| is_structural(&target.kind) || target.kind == NodeKind::File)
        {
            continue;
        }
        if walk.push(target, max_nodes) {
            next.push(target);
        }
        if walk.seen.contains(&target) {
            walk.edges.insert(edge);
        }
    }
}

fn retain_expose_edges(
    state: &RepositoryState,
    endpoint: NodeIndex,
    shown: &[NodeIndex],
    edges: &mut BTreeSet<EdgeIndex>,
) {
    for edge in state.graph().incoming_edges(endpoint) {
        let Some(item) = state.graph().edge_at(edge) else {
            continue;
        };
        if item.kind == EdgeKind::Exposes
            && state
                .graph()
                .node_index(item.source.as_str())
                .is_some_and(|source| shown.contains(&source))
        {
            edges.insert(edge);
        }
    }
}

pub(super) fn source_excerpts(
    state: &RepositoryState,
    args: &Value,
    nodes: &[&weavatrix_graph::Node],
) -> Vec<Value> {
    let max = usize::try_from(arg_u64(args, "max_excerpts").unwrap_or(8)).unwrap_or(8);
    let context = arg_u64(args, "context_lines").unwrap_or(4);
    let mut files = BTreeSet::new();
    nodes
        .iter()
        .filter(|node| {
            node.span
                .as_ref()
                .is_some_and(|span| files.insert(span.file.clone()))
        })
        .filter_map(|node| {
            crate::operations::source::read_source(
                state,
                &json!({"label": node.id.as_str(), "before": context, "after": context}),
            )
            .ok()
        })
        .take(max)
        .collect()
}
