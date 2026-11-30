use crate::engine::RepositoryState;
use blazingly_json::{Value, json};
use std::collections::BTreeSet;
use weavatrix_graph::{EdgeIndex, Graph, GraphView, NodeIndex};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StopReason {
    Complete,
    MaxNodes,
    MaxDepth,
    MaxWork,
}

impl StopReason {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Complete => "COMPLETE",
            Self::MaxNodes => "MAX_NODES",
            Self::MaxDepth => "MAX_DEPTH",
            Self::MaxWork => "MAX_WORK",
        }
    }

    /// The bound that cut the walk, as it is named in `limits`.
    fn cut(self) -> Option<&'static str> {
        match self {
            Self::Complete => None,
            Self::MaxNodes => Some("max_nodes"),
            Self::MaxDepth => Some("max_depth"),
            Self::MaxWork => Some("max_work"),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct FrontierHop {
    pub from: NodeIndex,
    pub edge: EdgeIndex,
    pub to: NodeIndex,
}

#[derive(Clone, Debug)]
pub(crate) struct WalkResult {
    pub nodes: Vec<(NodeIndex, usize)>,
    pub edges: BTreeSet<EdgeIndex>,
    pub frontier: Vec<FrontierHop>,
    pub stop: StopReason,
}

/// Most cut hops one answer lists when the caller asks for the frontier.
pub(super) const FRONTIER_LISTED: usize = 200;

impl WalkResult {
    pub(crate) fn evidence_complete(&self) -> bool {
        self.stop == StopReason::Complete && self.frontier.is_empty()
    }

    /// The bounds that cut this walk, for `limits`.
    pub(super) fn cuts(&self) -> Vec<&'static str> {
        let stop = if self.stop == StopReason::Complete && !self.frontier.is_empty() {
            StopReason::MaxNodes
        } else {
            self.stop
        };
        stop.cut().into_iter().collect()
    }

    /// Bounds of the walk. The cut hops are counted on `omitted`; they are
    /// listed, by node id and relation, only when the caller opts in with
    /// `include_frontier`, and at most [`FRONTIER_LISTED`] of them.
    pub(super) fn report(&self, graph: &Graph, include_frontier: bool) -> Value {
        let complete = self.evidence_complete();
        let listed = if include_frontier {
            self.frontier.len().min(FRONTIER_LISTED)
        } else {
            0
        };
        let mut report = json!({
            "execution_status": "OK",
            "evidence_completeness": if complete { "COMPLETE" } else { "INCOMPLETE" },
            "stop_reason": self.stop.as_str(),
            "mode": "witness",
            "omitted": {
                "count": self.frontier.len(),
                "count_is_exact": complete,
                "listed": listed
            }
        });
        if include_frontier && let Some(object) = report.as_object_mut() {
            let id = |index: NodeIndex| graph.node_at(index).map(|node| node.id.as_str());
            let hops = self.frontier.iter().take(FRONTIER_LISTED).map(|hop| {
                json!({
                    "from": id(hop.from),
                    "to": id(hop.to),
                    "relation": graph.edge_at(hop.edge).map(|edge| edge.kind.as_str())
                })
            });
            object.insert("frontier".to_owned(), json!(hops.collect::<Vec<_>>()));
        }
        report
    }
}

/// Why a path search stopped: a found path is complete, otherwise the first
/// bound that cut the search.
pub(super) fn path_stop_reason(found: bool, hops: bool, work: bool) -> &'static str {
    if found {
        "COMPLETE"
    } else if hops {
        "MAX_HOPS"
    } else if work {
        "MAX_EDGES"
    } else {
        "COMPLETE"
    }
}

/// What ended a path search that found no path, and the bounds it ran under.
pub(super) struct PathStop {
    pub hops: bool,
    pub work: bool,
    pub max_hops: usize,
    pub max_edges: usize,
    pub examined: usize,
}

/// Plain words for a search that found no path: either the graph holds none
/// for these relations and direction, or a bound ended the search and the
/// caller can raise it.
pub(super) fn path_detail(stop: &PathStop) -> String {
    let mut parts = Vec::new();
    if stop.work {
        parts.push(format!(
            "The search stopped at max_edges {} after examining {} edges, before it reached the target or ran out of edges to follow, so a path may exist. Raise max_edges (try {}) and repeat.",
            stop.max_edges,
            stop.examined,
            stop.max_edges.saturating_mul(8)
        ));
    }
    if stop.hops {
        parts.push(format!(
            "The search stopped at max_hops {}: a node {} hops from the source still had an edge it did not follow, so a longer path may exist. Raise max_hops (try {}) and repeat.",
            stop.max_hops,
            stop.max_hops,
            stop.max_hops.saturating_mul(2).max(1)
        ));
    }
    if parts.is_empty() {
        return format!(
            "No path exists: the search followed every edge reachable from the source ({} examined) for these relations and direction without reaching the target.",
            stop.examined
        );
    }
    parts.push("This is not evidence that no path exists.".to_owned());
    parts.join(" ")
}

/// The bounds that cut a path search, as they are named in `limits`.
pub(super) fn path_cuts(hops: bool, work: bool) -> Vec<&'static str> {
    [(hops, "max_hops"), (work, "max_edges")]
        .into_iter()
        .filter_map(|(cut, name)| cut.then_some(name))
        .collect()
}

/// A budget trims edges from the tail, so a budgeted answer orders them by
/// the farther endpoint's distance from the seeds; an edge to a node the
/// answer does not list goes last.
pub(super) fn ordered_edges(
    state: &RepositoryState,
    walk: &WalkResult,
    args: &Value,
    budgeted: bool,
) -> Vec<weavatrix_graph::EdgeIndex> {
    let mut edges = walk.edges.iter().copied().collect::<Vec<_>>();
    if !budgeted {
        return edges;
    }
    let distance = walk
        .nodes
        .iter()
        .filter(|(index, _)| crate::operations::node_is_visible(state, index.index(), args))
        .map(|(index, distance)| (*index, *distance))
        .collect::<std::collections::BTreeMap<_, _>>();
    let near = |node| distance.get(&node).copied().unwrap_or(usize::MAX);
    edges.sort_by_key(|edge| {
        state
            .graph()
            .edge_endpoints(*edge)
            .map_or(usize::MAX, |ends| {
                near(ends.source()).max(near(ends.target()))
            })
    });
    edges
}

/// A budget that dropped evidence is a cut like any other bound.
pub(super) fn mark_budget_cut(report: &mut Value) {
    let Some(object) = report.as_object_mut() else {
        return;
    };
    object.insert("truncated".to_owned(), json!(true));
    object.insert("evidence_completeness".to_owned(), json!("INCOMPLETE"));
    let limits = object
        .entry("limits".to_owned())
        .or_insert_with(|| json!([]));
    if let Some(limits) = limits.as_array_mut()
        && !limits.iter().any(|limit| limit == "token_budget")
    {
        limits.push(json!("token_budget"));
    }
}
