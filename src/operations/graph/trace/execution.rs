use super::handler::Resolution;
use super::lookup::is_structural;
use crate::engine::RepositoryState;
use crate::operations::arg_u64;
use blazingly_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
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

    /// Give the earliest available call chain priority over its siblings
    /// when a budget trims the suffix of the list.
    pub(super) fn prioritize_chain(&mut self, state: &RepositoryState, resolution: &Resolution) {
        let Some(first) = self.ordered.first() else {
            return;
        };
        let roots = std::iter::once(*first).chain(
            resolution
                .handlers
                .iter()
                .copied()
                .filter(|node| self.seen.contains(node)),
        );
        let mut prefix = roots.collect::<Vec<_>>();
        let mut used = prefix.iter().copied().collect::<BTreeSet<_>>();
        let order = self
            .ordered
            .iter()
            .enumerate()
            .map(|(offset, node)| (*node, offset))
            .collect::<BTreeMap<_, _>>();
        let seed = resolution
            .handlers
            .first()
            .or(resolution.inline_calls.first());
        let Some(mut caller) = seed.copied().filter(|node| self.seen.contains(node)) else {
            return;
        };
        if used.insert(caller) {
            prefix.push(caller);
        }
        while let Some(next) = state
            .graph()
            .outgoing_edges(caller)
            .filter(|edge| self.edges.contains(edge))
            .filter_map(|edge| call_target(state, state.graph().edge_at(edge)?))
            .filter(|target| !used.contains(target))
            .min_by_key(|target| order[target])
        {
            prefix.push(next);
            used.insert(next);
            caller = next;
        }
        prefix.extend(
            self.ordered
                .iter()
                .copied()
                .filter(|node| !used.contains(node)),
        );
        self.ordered = prefix;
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
    walk.edges
        .extend(resolution.bindings.iter().copied().filter(|index| {
            state
                .graph()
                .edge_at(*index)
                .and_then(|edge| state.graph().node_index(edge.target.as_str()))
                .is_some_and(|target| walk.seen.contains(&target))
        }));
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
            frontier.clear();
            break;
        }
        frontier = next;
    }
    for node in frontier {
        for edge in state.graph().outgoing_at(node) {
            if let Some(target) = call_target(state, edge)
                && !walk.seen.contains(&target)
            {
                walk.skipped.insert(target);
            }
        }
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
        let Some(target) = call_target(state, item) else {
            continue;
        };
        if walk.push(target, max_nodes) {
            next.push(target);
        }
        if walk.seen.contains(&target) {
            walk.edges.insert(edge);
        }
    }
}

fn call_target(state: &RepositoryState, edge: &weavatrix_graph::Edge) -> Option<NodeIndex> {
    if edge.kind != EdgeKind::Calls {
        return None;
    }
    let target = state.graph().node_index(edge.target.as_str())?;
    let node = state.graph().node_at(target)?;
    (!is_structural(&node.kind) && node.kind != NodeKind::File).then_some(target)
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
    compact_route: bool,
) -> Vec<Value> {
    let max_default = if compact_route { 2 } else { 8 };
    let context_default = if compact_route { 2 } else { 4 };
    let max = usize::try_from(arg_u64(args, "max_excerpts").unwrap_or(max_default)).unwrap_or(8);
    let context = arg_u64(args, "context_lines").unwrap_or(context_default);
    let mut files = BTreeSet::new();
    nodes
        .iter()
        .filter(|node| {
            node.span
                .as_ref()
                .is_some_and(|span| files.insert(span.file.clone()))
        })
        .filter_map(|node| {
            let source = if compact_route {
                let span = node.span.as_ref()?;
                let line = if node.kind == NodeKind::Endpoint {
                    span.end.line
                } else {
                    span.start.line
                };
                json!({"path": span.file, "start_line": line, "before": context, "after": context})
            } else {
                json!({"label": node.id.as_str(), "before": context, "after": context})
            };
            crate::operations::source::read_source(state, &source).ok()
        })
        .take(max)
        .collect()
}
