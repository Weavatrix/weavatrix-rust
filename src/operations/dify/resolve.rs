//! Label resolution restricted to the Dify domain.
//!
//! The repository-wide matcher answers with any node that carries the label,
//! so an n8n node titled `Send Invoice` or a Rust struct named `Start` could
//! become the subject of a Dify answer. These tools only ever select a Dify
//! app, a Dify node, or a variable that a Dify app declares. A raw Dify node
//! id from the export (`llm_node`) resolves through its `node_id:` fact.

use crate::engine::RepositoryState;
use crate::operations::domain_walk::empty_label;
use blazingly_json::{Value, json};
use weavatrix_graph::{EdgeKind, Node, NodeIndex};

const LISTED: usize = 8;

/// One Dify subject, an `EMPTY` report, or an ambiguity error.
pub(super) fn resolve(
    state: &RepositoryState,
    label: &str,
) -> Result<Result<NodeIndex, Value>, String> {
    let graph = state.graph();
    if let Some(index) = graph.node_index(label) {
        return Ok(if is_dify_subject(state, index) {
            Ok(index)
        } else {
            Err(not_dify(label))
        });
    }
    let mut matches = by_label(state, label);
    if matches.is_empty() {
        matches = by_raw_id(state, label);
    }
    match matches.as_slice() {
        [] => Ok(Err(empty_label(label))),
        [index] => Ok(Ok(*index)),
        many => {
            let listed = many
                .iter()
                .take(LISTED)
                .filter_map(|index| graph.node_at(*index).map(|node| node.id.as_str()))
                .collect::<Vec<_>>()
                .join(", ");
            Err(format!(
                "ambiguous Dify label {label:?} ({} matches); use one of: {listed}",
                many.len()
            ))
        }
    }
}

fn by_label(state: &RepositoryState, label: &str) -> Vec<NodeIndex> {
    indexes(state)
        .filter(|(_, node)| node.label == label)
        .map(|(index, _)| index)
        .filter(|index| is_dify_subject(state, *index))
        .collect()
}

fn by_raw_id(state: &RepositoryState, label: &str) -> Vec<NodeIndex> {
    let fact = format!("node_id:{label}");
    let graph = state.graph();
    let mut found = indexes(state)
        .filter(|(_, node)| node.label == fact)
        .flat_map(|(index, _)| graph.incoming_at(index))
        .filter_map(|edge| graph.node_index(edge.source.as_str()))
        .filter(|index| {
            graph
                .node_at(*index)
                .is_some_and(|node| node.kind.as_str() == "dify.node")
        })
        .collect::<Vec<_>>();
    found.sort_unstable();
    found.dedup();
    found
}

fn indexes(state: &RepositoryState) -> impl Iterator<Item = (NodeIndex, &Node)> {
    state
        .graph()
        .nodes()
        .iter()
        .enumerate()
        .filter_map(|(index, node)| Some((NodeIndex::new(u32::try_from(index).ok()?), node)))
}

/// A Dify app or node, or a variable a Dify app contains.
pub(super) fn is_dify_subject(state: &RepositoryState, index: NodeIndex) -> bool {
    let graph = state.graph();
    let Some(node) = graph.node_at(index) else {
        return false;
    };
    if matches!(node.kind.as_str(), "dify.app" | "dify.node") {
        return true;
    }
    graph.incoming_at(index).any(|edge| {
        edge.kind == EdgeKind::Contains
            && graph
                .node(edge.source.as_str())
                .is_some_and(|owner| owner.kind.as_str() == "dify.app")
    })
}

fn not_dify(label: &str) -> Value {
    json!({
        "label": label,
        "state": "EMPTY",
        "reason": "the id names a node outside the Dify domain",
        "items": []
    })
}
