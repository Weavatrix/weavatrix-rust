use super::locations;
use super::model::{
    DomainRecord, LinkRecord, WorkflowRecord, configured_with, depends_on_output, flows_to,
    handles_error, port_key,
};
use crate::model::Diagnostic;
use blazingly_json::Value;
use std::collections::BTreeMap;
use weavatrix_graph::{NodeKind, SourceSpan};

/// One `connections[source][kind][output]` slot being attached.
struct Slot<'a> {
    source_key: &'a str,
    source_name: &'a str,
    kind: &'a str,
    output_index: usize,
    /// The last `main` output of an `onError: continueErrorOutput` node.
    error_path: bool,
}

pub(super) fn collect(
    workflow: &mut WorkflowRecord,
    connections: Option<&Value>,
    names: &BTreeMap<String, String>,
    path: &str,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Some(Value::Object(groups)) = connections else {
        return;
    };
    let span = locations::file_span(path);
    for (source_name, group) in groups {
        let Some(source_key) = names.get(source_name) else {
            diagnostics.push(unknown_node(workflow, "source", source_name, &span));
            continue;
        };
        let error_output = workflow
            .nodes
            .iter()
            .any(|node| node.key == *source_key && node.error_output);
        let Value::Object(kinds) = group else {
            continue;
        };
        for (kind, slots) in kinds {
            let Some(slots) = slots.as_array() else {
                continue;
            };
            for (output_index, slot) in slots.iter().enumerate() {
                let Some(targets) = slot.as_array() else {
                    continue;
                };
                let slot = Slot {
                    source_key,
                    source_name,
                    kind,
                    output_index,
                    error_path: error_output
                        && kind == "main"
                        && slots.len() > 1
                        && output_index + 1 == slots.len(),
                };
                for target in targets {
                    add_link(workflow, names, &slot, target, &span, diagnostics);
                }
            }
        }
    }
}

fn add_link(
    workflow: &mut WorkflowRecord,
    names: &BTreeMap<String, String>,
    slot: &Slot<'_>,
    target: &Value,
    span: &SourceSpan,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Some(target_name) = target.get("node").and_then(Value::as_str) else {
        return;
    };
    let Some(target_key) = names.get(target_name) else {
        diagnostics.push(unknown_node(workflow, "target", target_name, span));
        return;
    };
    let input_index =
        usize::try_from(target.get("index").and_then(Value::as_u64).unwrap_or(0)).unwrap_or(0);
    let target_kind = target
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or(slot.kind);
    if slot.kind.starts_with("ai_") || target_kind.starts_with("ai_") {
        attach_ai_resource(workflow, slot, target_key, span);
        return;
    }
    let out_port = port_key(slot.source_key, "out", slot.kind, slot.output_index);
    let in_port = port_key(target_key, "in", target_kind, input_index);
    workflow.links.push(LinkRecord {
        from: out_port,
        to: in_port,
        kind: flows_to(),
        span: span.clone(),
        detail: format!(
            "{}/{}:{} -> {target_name}/{target_kind}:{input_index}",
            slot.source_name, slot.kind, slot.output_index
        ),
    });
    workflow.links.push(LinkRecord {
        from: target_key.clone(),
        to: slot.source_key.to_owned(),
        kind: depends_on_output(),
        span: span.clone(),
        detail: format!("uses output {} of {}", slot.output_index, slot.source_name),
    });
    if slot.kind == "error" || target_kind == "error" || slot.error_path {
        workflow.links.push(LinkRecord {
            from: slot.source_key.to_owned(),
            to: target_key.clone(),
            kind: handles_error(),
            span: span.clone(),
            detail: if slot.error_path {
                format!(
                    "error output main:{} (continueErrorOutput)",
                    slot.output_index
                )
            } else {
                "configured error output".into()
            },
        });
    }
}

/// A model, tool, or memory attached to an agent configures that agent; it is
/// not execution flow. The agent depends on the attached node, and the role
/// stays visible as an `n8n.ai` label owned by the agent.
fn attach_ai_resource(
    workflow: &mut WorkflowRecord,
    slot: &Slot<'_>,
    target_key: &str,
    span: &SourceSpan,
) {
    workflow.domains.push(DomainRecord {
        owner: target_key.to_owned(),
        name: format!("{}:{}", slot.kind, slot.source_name),
        kind: NodeKind::custom("n8n.ai").unwrap_or(NodeKind::Service),
        relation: configured_with(),
        span: span.clone(),
    });
    workflow.links.push(LinkRecord {
        from: target_key.to_owned(),
        to: slot.source_key.to_owned(),
        kind: depends_on_output(),
        span: span.clone(),
        detail: format!("{} from {}", slot.kind, slot.source_name),
    });
}

/// A connection end that names no node, or names several nodes that share a
/// display name, cannot be attributed; say which of the two it is.
fn unknown_node(
    workflow: &WorkflowRecord,
    role: &str,
    name: &str,
    span: &SourceSpan,
) -> Diagnostic {
    let count = workflow
        .nodes
        .iter()
        .filter(|node| node.name == name)
        .count();
    let (code, message) = if count > 1 {
        (
            format!("n8n.ambiguous_{role}"),
            format!(
                "connection {role} {name:?} names {count} nodes; the connection cannot be attributed to one of them"
            ),
        )
    } else {
        (
            format!("n8n.unknown_{role}"),
            format!("connection {role} {name:?} is not a node in this workflow"),
        )
    };
    Diagnostic {
        code,
        message,
        span: Some(span.clone()),
    }
}

pub(super) fn record_name_conflicts(record: &WorkflowRecord, diagnostics: &mut Vec<Diagnostic>) {
    let mut names = BTreeMap::<&str, u32>::new();
    let mut ids = BTreeMap::<&str, u32>::new();
    for node in &record.nodes {
        *names.entry(node.name.as_str()).or_default() += 1;
        if !node.id.is_empty() {
            *ids.entry(node.id.as_str()).or_default() += 1;
        }
    }
    for (name, count) in names {
        if count > 1 {
            diagnostics.push(Diagnostic {
                code: "n8n.duplicate_name".into(),
                message: format!(
                    "node display name {name:?} is used {count} times in one workflow"
                ),
                span: Some(record.span.clone()),
            });
        }
    }
    for (id, count) in ids {
        if count > 1 {
            diagnostics.push(Diagnostic {
                code: "n8n.duplicate_id".into(),
                message: format!("node id {id:?} is used {count} times in one workflow"),
                span: Some(record.span.clone()),
            });
        }
    }
}

/// Connections address nodes by display name, so only unique names attach.
pub(super) fn unique_connection_names(record: &WorkflowRecord) -> BTreeMap<String, String> {
    let mut counts = BTreeMap::<&str, u32>::new();
    for node in &record.nodes {
        *counts.entry(node.name.as_str()).or_default() += 1;
    }
    record
        .nodes
        .iter()
        .filter(|node| counts.get(node.name.as_str()).copied() == Some(1))
        .map(|node| (node.name.clone(), node.key.clone()))
        .collect()
}
