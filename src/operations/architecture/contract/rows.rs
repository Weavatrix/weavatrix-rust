//! How violation rows present the rule, the nodes and the edge they cite.

use blazingly_json::{Value, json};

/// Rows a brief keeps of a transitive path; the rest are counted.
const PATH_FILES_SHOWN: usize = 8;

/// The rule as a row cites it. A rule without `severity` is an `error` rule.
pub(in crate::operations::architecture) fn rule_stub(rule: &Value) -> Value {
    json!({
        "id": rule["id"],
        "action": rule["action"],
        "severity": rule.get("severity").cloned().unwrap_or_else(|| json!("error"))
    })
}

pub(in crate::operations::architecture) fn present_node(node: &weavatrix_graph::Node) -> Value {
    let mut value = crate::operations::graph::compact_node(node);
    if let Some(object) = value.as_object_mut() {
        object.remove("span");
    }
    value
}

pub(in crate::operations::architecture) fn present_edge(edge: &weavatrix_graph::Edge) -> Value {
    let mut value = crate::operations::graph::compact_edge(edge);
    if let Some(object) = value.as_object_mut() {
        object.remove("source");
        object.remove("target");
    }
    value
}

/// One fingerprint with the evidence that decides it: the rule and its
/// severity, both endpoints, the edge kind and line, and the measured value
/// against its limit. The rule body and long path witnesses stay out.
pub(in crate::operations::architecture) fn brief(violation: &Value) -> Value {
    let rule = &violation["rule"];
    let severity = rule
        .get("severity")
        .cloned()
        .unwrap_or_else(|| json!("error"));
    let mut row = json!({
        "fingerprint": violation["fingerprint"],
        "category": violation.get("category").cloned().unwrap_or_else(|| json!("dependency")),
        "rule": rule["id"],
        "action": rule["action"],
        "severity": severity,
        "source": violation["source"],
        "target": violation["target"],
        "evidence": evidence(violation)
    });
    if let (Some(edge), Some(object)) = (violation.get("edge"), row.as_object_mut()) {
        object.insert(
            "edge".to_owned(),
            json!({"kind": edge["kind"], "line": edge["line"], "coupling": edge["coupling"]}),
        );
    }
    row
}

fn evidence(violation: &Value) -> Value {
    let mut evidence = violation
        .get("evidence")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if !evidence.contains_key("kind") {
        evidence.insert("kind".to_owned(), json!("forbidden_dependency"));
    }
    if let Some(diagnostic) = evidence.remove("diagnostic") {
        evidence.insert("diagnostic".to_owned(), diagnostic["message"].clone());
    }
    if let Some(files) = evidence.get_mut("path_files").and_then(Value::as_array_mut)
        && files.len() > PATH_FILES_SHOWN
    {
        let total = files.len();
        files.truncate(PATH_FILES_SHOWN);
        evidence.insert("path_files_total".to_owned(), json!(total));
    }
    Value::Object(evidence)
}
