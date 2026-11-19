use blazingly_json::{Value, json};
use std::collections::BTreeSet;
use weavatrix_graph::{EdgeIndex, Graph, NodeIndex};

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
