//! The rows `n8n_context` reports: which n8n node a label names, what the
//! selected node reads, and who consumes it, including the Execute Workflow
//! nodes of other workflows that call it.

use super::view;
use crate::engine::RepositoryState;
use blazingly_json::{Value, json};
use std::collections::BTreeSet;
use weavatrix_graph::{AttributeValue, Edge, EdgeKind, Node, SourceSpan};

/// Incoming relations that make the source node a consumer of the target.
const CONSUMER_RELATIONS: &[&str] = &[
    "flows_to",
    "depends_on_output",
    "reads_field",
    "calls_workflow",
    "handles_error_with",
];
/// Relations a node uses to run another workflow.
const CALL_RELATIONS: &[&str] = &["calls_workflow", "handles_error_with"];
const REF_KIND: &str = "n8n.workflow_ref";
const ENTRY: &str = "entry:executeWorkflow";
/// The provenance detail every domain edge carries; it says nothing.
const GENERIC_DETAIL: &str = "domain evidence extracted from source";

/// The n8n node `label` names. Only `n8n.*` nodes count, so a Dify node or a
/// Rust symbol with the same title is never selected.
pub(super) fn resolve<'a>(
    state: &'a RepositoryState,
    label: &str,
) -> Result<Result<&'a Node, Value>, String> {
    if let Some(node) = state.graph().node(label) {
        return Ok(if is_n8n(node) {
            Ok(node)
        } else {
            Err(not_n8n(label, node))
        });
    }
    let matches = state
        .graph()
        .nodes()
        .iter()
        .filter(|node| node.label == label && is_n8n(node))
        .collect::<Vec<_>>();
    let production = matches
        .iter()
        .copied()
        .filter(|node| {
            !matches!(
                node.attributes.get("test_only"),
                Some(AttributeValue::Bool(true))
            )
        })
        .collect::<Vec<_>>();
    let chosen = if production.len() == 1 {
        production
    } else {
        matches
    };
    match chosen.as_slice() {
        [] => Ok(Err(crate::operations::domain_walk::empty_label(label))),
        [one] => Ok(Ok(one)),
        many => {
            let listed = many
                .iter()
                .take(8)
                .map(|node| node.id.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            Err(format!(
                "ambiguous n8n node label {label:?} ({} matches); use one of: {listed}",
                many.len()
            ))
        }
    }
}

fn is_n8n(node: &Node) -> bool {
    node.kind.as_str().starts_with("n8n.")
}

fn not_n8n(label: &str, node: &Node) -> Value {
    json!({
        "label": label,
        "state": "EMPTY",
        "reason": format!("{label} is a {} node, not an n8n node", node.kind.as_str()),
        "items": []
    })
}

/// Every domain and node the selected node points at, one row per distinct
/// (relation, target, evidence span). Secret-looking targets stay out.
pub(super) fn owned(state: &RepositoryState, node: &Node) -> Vec<Value> {
    let mut seen = BTreeSet::new();
    state
        .graph()
        .outgoing(&node.id)
        .filter_map(|edge| {
            let target = state.graph().node(edge.target.as_str())?;
            if view::secret_domain(&json!({"name": target.label})) {
                return None;
            }
            let span = evidence_span(edge).or(target.span.as_ref());
            if !seen.insert(key(edge, target, span)) {
                return None;
            }
            let mut row = json!({
                "id": target.id,
                "name": target.label,
                "kind": target.kind,
                "relation": edge.kind,
                "span": span,
                "target": edge.target
            });
            add_detail(&mut row, edge);
            Some(row)
        })
        .collect()
}

/// Who consumes `node`: direct readers, and for a workflow or its Execute
/// Workflow trigger, the nodes in other workflows that call it.
pub(super) fn consumers(state: &RepositoryState, node: &Node) -> Vec<Value> {
    let mut seen = BTreeSet::new();
    let mut rows = Vec::new();
    for edge in state
        .graph()
        .incoming(&node.id)
        .filter(|edge| CONSUMER_RELATIONS.contains(&edge.kind.as_str()))
    {
        push_consumer(state, edge, None, &mut seen, &mut rows);
    }
    for (reference, provider) in provided_refs(state, node) {
        let detail = format!("{}: provided by {}", reference.label, provider.label);
        for edge in state
            .graph()
            .incoming(&reference.id)
            .filter(|edge| CALL_RELATIONS.contains(&edge.kind.as_str()))
        {
            push_consumer(state, edge, Some(&detail), &mut seen, &mut rows);
        }
    }
    rows
}

fn push_consumer(
    state: &RepositoryState,
    edge: &Edge,
    detail: Option<&str>,
    seen: &mut BTreeSet<(String, String, Option<SourceSpan>)>,
    rows: &mut Vec<Value>,
) {
    let Some(source) = state.graph().node(edge.source.as_str()) else {
        return;
    };
    let span = evidence_span(edge).or(source.span.as_ref());
    if !seen.insert(key(edge, source, span)) {
        return;
    }
    let mut row = json!({
        "id": source.id,
        "label": source.label,
        "kind": source.kind,
        "relation": edge.kind,
        "span": span
    });
    match detail {
        Some(text) => {
            if let Some(object) = row.as_object_mut() {
                object.insert("detail".to_owned(), json!(text));
            }
        }
        None => add_detail(&mut row, edge),
    }
    rows.push(row);
}

/// The workflow references callers use to reach `node`: those its workflow
/// declares when `node` is the workflow or one of its Execute Workflow entries.
fn provided_refs<'a>(state: &'a RepositoryState, node: &'a Node) -> Vec<(&'a Node, &'a Node)> {
    let workflows: Vec<&Node> = if node.kind.as_str() == "n8n.workflow" {
        vec![node]
    } else if is_entry(state, node) {
        state
            .graph()
            .incoming(&node.id)
            .filter(|edge| edge.kind == EdgeKind::Contains)
            .filter_map(|edge| state.graph().node(edge.source.as_str()))
            .filter(|parent| parent.kind.as_str() == "n8n.workflow")
            .collect()
    } else {
        Vec::new()
    };
    workflows
        .into_iter()
        .flat_map(|workflow| {
            state
                .graph()
                .outgoing(&workflow.id)
                .filter(|edge| edge.kind == EdgeKind::Configures)
                .filter_map(|edge| state.graph().node(edge.target.as_str()))
                .filter(|target| target.kind.as_str() == REF_KIND)
                .map(move |reference| (reference, workflow))
        })
        .collect()
}

fn is_entry(state: &RepositoryState, node: &Node) -> bool {
    state
        .graph()
        .outgoing(&node.id)
        .filter_map(|edge| state.graph().node(edge.target.as_str()))
        .any(|target| target.label == ENTRY)
}

/// The edge's own source span when it locates more than the file: line 1 is
/// where whole-file evidence sits, so it says nothing a node span does not.
fn evidence_span(edge: &Edge) -> Option<&SourceSpan> {
    edge.provenance
        .span
        .as_ref()
        .filter(|span| span.start.line > 1)
}

fn key(
    edge: &Edge,
    node: &Node,
    span: Option<&SourceSpan>,
) -> (String, String, Option<SourceSpan>) {
    (
        edge.kind.as_str().to_owned(),
        node.id.as_str().to_owned(),
        span.cloned(),
    )
}

fn add_detail(row: &mut Value, edge: &Edge) {
    if edge.kind == EdgeKind::Contains {
        return;
    }
    let Some(detail) = edge
        .provenance
        .detail
        .as_deref()
        .filter(|detail| !detail.is_empty() && *detail != GENERIC_DETAIL)
    else {
        return;
    };
    if let Some(object) = row.as_object_mut() {
        object.insert("detail".to_owned(), json!(detail));
    }
}
