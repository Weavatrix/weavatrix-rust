//! The default `verified_change` answer: the verdict and its blockers, which
//! are always computed from the complete checks, plus a bounded summary of
//! each heavy section with its totals. `detail: "full"` returns every section
//! as the checks produced it; `sections` names the ones to return in full.

use crate::operations::optional_str;
use blazingly_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// Sections that are summarized unless they are asked for.
pub(super) const HEAVY: &[&str] = &[
    "changeImpact",
    "graphBaseline",
    "architecture",
    "audit",
    "duplicates",
    "apiContract",
    "retrieval",
    "dataFlow",
];

const ROWS: usize = 5;

/// The sections to return in full.
pub(super) fn requested(args: &Value) -> Result<BTreeSet<&'static str>, String> {
    let detail = optional_str(args, "detail")?.unwrap_or("summary");
    if !matches!(detail, "summary" | "full") {
        return Err("detail must be summary or full".to_owned());
    }
    if detail == "full" {
        return Ok(HEAVY.iter().copied().collect());
    }
    let Some(value) = args.get("sections") else {
        return Ok(BTreeSet::new());
    };
    let names = value
        .as_array()
        .ok_or("sections must be an array of section names")?;
    let mut picked = BTreeSet::new();
    for name in names {
        let name = name.as_str().unwrap_or_default();
        let known = HEAVY.iter().find(|item| **item == name).ok_or_else(|| {
            format!(
                "unknown verified_change section {name:?}; expected one of {}",
                HEAVY.join(", ")
            )
        })?;
        picked.insert(*known);
    }
    Ok(picked)
}

/// Replaces every heavy section the caller did not ask for with its summary
/// and records which sections are summarized.
pub(super) fn apply(report: &mut Value, full: &BTreeSet<&'static str>) -> Result<(), String> {
    let mut summarized = Vec::new();
    for name in HEAVY {
        if full.contains(name) {
            continue;
        }
        let Some(section) = report.get_mut(*name) else {
            continue;
        };
        let compact = match *name {
            "changeImpact" => impact(section)?,
            "graphBaseline" => keep_evidence(
                section,
                &[
                    "status",
                    "base",
                    "head",
                    "target_kind",
                    "completeness",
                    "counts",
                ],
            ),
            "architecture" => architecture(section),
            "audit" => audit(section),
            "duplicates" => duplicates(section),
            "retrieval" => summary_head(section, "selected", ROWS),
            "dataFlow" => summary_head(section, "edges", 8),
            _ => keep_evidence(section, &["status", "verdict"]),
        };
        // A section the summary leaves as it was (a PLANNED or SKIPPED stub)
        // is not named as summarized.
        if compact != *section {
            *section = compact;
            summarized.push(*name);
        }
    }
    if let Some(object) = report.as_object_mut() {
        object.insert(
            "detail".to_owned(),
            json!({
                "mode": if summarized.is_empty() { "full" } else { "summary" },
                "summarized": summarized,
                "full_sections": full.iter().collect::<Vec<_>>()
            }),
        );
    }
    Ok(())
}

fn summary_head(section: &Value, key: &str, max: usize) -> Value {
    let mut out = section.clone();
    if let Some(object) = out.as_object_mut()
        && object
            .get(key)
            .and_then(Value::as_array)
            .is_some_and(|items| items.len() > max)
    {
        head(object, key, max);
    }
    out
}

fn impact(section: &Value) -> Result<Value, String> {
    let mut impact = section.clone();
    super::super::change::bound_impact(&mut impact, &json!({"max_changed_symbols": 10}))?;
    if let Some(object) = impact.as_object_mut() {
        head(object, "impacted_nodes", 10);
        head(object, "unresolved_seeds", ROWS);
        head(object, "changed_files", 20);
        let witnesses = object
            .remove("impact_witnesses")
            .and_then(|rows| rows.as_array().map(Vec::len))
            .unwrap_or(0);
        object
            .entry("impact_witnesses_total")
            .or_insert_with(|| json!(witnesses));
        object.remove("git");
    }
    Ok(impact)
}

fn architecture(section: &Value) -> Value {
    let mut out = section.clone();
    if let Some(object) = out.as_object_mut() {
        for key in ["new", "existing", "excepted", "fixed"] {
            head(object, key, ROWS);
        }
        if let Some(evidence) = object.get_mut("evidence").and_then(Value::as_object_mut) {
            planned_files(evidence);
        }
    }
    out
}

/// The plan phase names the rules of every intended file. The summary groups
/// the files by component with the ids of the rules that govern them and
/// lists the first files by name; `sections: ["architecture"]` returns every
/// file row with its full rules.
fn planned_files(evidence: &mut Map<String, Value>) {
    let Some(rows) = evidence.get("files").and_then(Value::as_array).cloned() else {
        return;
    };
    // Component key -> (component value, files, rule ids). A file row is an
    // object with a contract; without one it is the bare path.
    let mut components = BTreeMap::<String, (Value, usize, BTreeSet<String>)>::new();
    for row in rows.iter().filter(|row| row.is_object()) {
        let component = row["component"].clone();
        let group = components
            .entry(component.as_str().unwrap_or_default().to_owned())
            .or_insert_with(|| (component, 0, BTreeSet::new()));
        group.1 += 1;
        group.2.extend(rule_ids(row));
    }
    let shown = rows
        .iter()
        .take(ROWS)
        .map(|row| {
            if row.is_object() {
                json!({"file": row["file"], "component": row["component"], "rule_ids": rule_ids(row)})
            } else {
                row.clone()
            }
        })
        .collect::<Vec<_>>();
    evidence.insert("files".to_owned(), json!(shown));
    evidence.insert("files_total".to_owned(), json!(rows.len()));
    evidence.insert("files_truncated".to_owned(), json!(rows.len() > ROWS));
    if !components.is_empty() {
        let rules = components
            .values()
            .flat_map(|(_, _, ids)| ids.iter())
            .collect::<BTreeSet<_>>()
            .len();
        let groups = components
            .into_values()
            .map(|(component, files, ids)| {
                json!({"component": component, "files_total": files, "rule_ids": ids})
            })
            .collect::<Vec<_>>();
        evidence.insert("components".to_owned(), json!(groups));
        evidence.insert("rules_total".to_owned(), json!(rules));
    }
}

fn rule_ids(row: &Value) -> BTreeSet<String> {
    row["rules"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|rule| rule["id"].as_str())
        .map(str::to_owned)
        .collect()
}

fn audit(section: &Value) -> Value {
    let mut out = Map::new();
    for (key, value) in section.as_object().into_iter().flatten() {
        if key.ends_with("_report") {
            out.insert(key.clone(), report_counts(value));
        } else if key == "debt" {
            let mut debt = value.clone();
            if let Some(object) = debt.as_object_mut() {
                object.remove("findings");
            }
            out.insert(key.clone(), debt);
        } else if key == "scope" {
            let scope = ["production_files", "test_files", "classified_files"]
                .into_iter()
                .filter_map(|name| {
                    value
                        .get(name)
                        .map(|count| (name.to_owned(), count.clone()))
                })
                .collect::<Map<String, Value>>();
            out.insert(key.clone(), Value::Object(scope));
        } else {
            out.insert(key.clone(), value.clone());
        }
    }
    head(&mut out, "findings", ROWS);
    Value::Object(out)
}

fn report_counts(report: &Value) -> Value {
    let findings = report["findings"].as_array().map_or(0, Vec::len);
    json!({
        "execution": report.get("execution"),
        "findings_total": report.get("findings_total").cloned().unwrap_or(json!(findings))
    })
}

fn duplicates(section: &Value) -> Value {
    let count = |key: &str| {
        section
            .pointer(&format!("/report/{key}"))
            .and_then(Value::as_array)
            .map_or(0, Vec::len)
    };
    let mut out = section.clone();
    if let Some(object) = out.as_object_mut()
        && object.remove("report").is_some()
    {
        object.insert("families_total".to_owned(), json!(count("families")));
        object.insert("pairs_total".to_owned(), json!(count("pairs")));
    }
    out
}

/// Keeps the section's own state and the named keys of its `evidence`.
fn keep_evidence(section: &Value, keys: &[&str]) -> Value {
    let mut out = section.clone();
    if let Some(object) = out.as_object_mut()
        && let Some(evidence) = object.get("evidence").and_then(Value::as_object)
    {
        let kept = keys
            .iter()
            .filter_map(|key| {
                evidence
                    .get(*key)
                    .map(|value| ((*key).to_owned(), value.clone()))
            })
            .collect::<Map<String, Value>>();
        object.insert("evidence".to_owned(), Value::Object(kept));
    }
    out
}

/// Keeps the first `max` rows of `key` and states the total. A total and a
/// cut that an earlier bound already recorded are kept.
fn head(object: &mut Map<String, Value>, key: &str, max: usize) {
    let Some(rows) = object.get_mut(key).and_then(Value::as_array_mut) else {
        return;
    };
    let shown = rows.len();
    rows.truncate(max);
    let earlier = object
        .get(&format!("{key}_truncated"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !object.contains_key(&format!("{key}_total")) {
        object.insert(format!("{key}_total"), json!(shown));
    }
    object.insert(format!("{key}_truncated"), json!(earlier || shown > max));
}
