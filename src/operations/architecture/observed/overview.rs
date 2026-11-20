//! Bounded view of the architecture hypotheses. The summary and a compact
//! page carry this view; `response_detail: "full"` keeps the section as the
//! analysis produced it. Nothing here re-decides a status: rows are copied,
//! shortened, or counted.

use blazingly_json::{Value, json};
use std::collections::BTreeMap;

/// Serialized bytes the section may take with its evidence inline. A larger
/// section is answered as a digest of names, statuses, and counts.
const EVIDENCE_BUDGET: usize = 6_000;
const INLINE: &str = "inline";
const DIGEST: &str = "digest";
const REFERENCE_REQUEST: &str = "response_detail=full lists pattern_catalog, the closure row of every pattern, style_rank, and the rule notes";
const DIGEST_FOLLOW_UP: &str = "Past the inline byte budget: rows are names, statuses, and counts. response_detail=full returns the evidence and the rule reference.";

/// The rule-table reference and the prose notes leave; the observations stay
/// while they fit [`EVIDENCE_BUDGET`].
pub(super) fn of(full: &Value) -> Value {
    let inline = inline(full);
    let fits = blazingly_json::to_vec(&inline).is_ok_and(|bytes| bytes.len() <= EVIDENCE_BUDGET);
    if fits { inline } else { digest(full) }
}

fn inline(full: &Value) -> Value {
    let mut view = full.clone();
    let reference = reference(&full["detection"]);
    let Some(object) = view.as_object_mut() else {
        return view;
    };
    object.remove("note");
    object.insert("evidence".to_owned(), json!(INLINE));
    if let Some(detection) = object.get_mut("detection").and_then(Value::as_object_mut) {
        for key in ["note", "pattern_catalog", "closure", "style_rank"] {
            detection.remove(key);
        }
        detection.insert("rule_reference".to_owned(), reference);
    }
    view
}

/// Counts of the static rule table, with the request that returns its rows.
fn reference(detection: &Value) -> Value {
    let mut value = counts(detection);
    value["rows"] = json!(REFERENCE_REQUEST);
    value
}

fn counts(detection: &Value) -> Value {
    let mut proofs = BTreeMap::<&str, usize>::new();
    let rows = detection["closure"].as_array();
    for proof in rows
        .into_iter()
        .flatten()
        .filter_map(|row| row["proof"].as_str())
    {
        *proofs.entry(proof).or_default() += 1;
    }
    json!({
        "patterns_total": rows.map_or(0, Vec::len),
        "closure": proofs
    })
}

fn digest(full: &Value) -> Value {
    let detection = &full["detection"];
    let health = &detection["health"];
    json!({
        "schema_version": full["schema_version"],
        "evidence": DIGEST,
        "hypotheses": rows(&full["hypotheses"], &["name", "status"]),
        "detection": {
            "rule_table": detection["rule_table"],
            "rule_version": detection["rule_version"],
            "languages": detection["languages"],
            "architecture": detection["architecture"],
            "patterns": rows(&detection["patterns"], &["name", "status"]),
            "gaps": rows(&detection["gaps"], &["kind", "pattern"]),
            "health": {
                "status": health["status"],
                "basis": health["basis"],
                "style": health["style"],
                "smells": names(&health["smells"])
            },
            "rule_reference": counts(detection)
        },
        "follow_up": DIGEST_FOLLOW_UP
    })
}

/// Every row survives; only the named fields of each are kept.
fn rows(list: &Value, keys: &[&str]) -> Vec<Value> {
    list.as_array()
        .into_iter()
        .flatten()
        .map(|row| {
            let mut brief = json!({});
            if let Some(object) = brief.as_object_mut() {
                for key in keys {
                    object.insert((*key).to_owned(), row[*key].clone());
                }
            }
            brief
        })
        .collect()
}

fn names(list: &Value) -> Vec<&str> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| row["name"].as_str())
        .collect()
}
