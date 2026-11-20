//! Presentation bounds for the `change_impact` answer. The analysis keeps
//! every row; the answer lists a bounded share of them and states the totals,
//! so a capped list is never mistaken for the whole change.

use crate::operations::{optional_bool, optional_str, optional_u64};
use blazingly_json::{Value, json};
use std::collections::BTreeMap;

const DEFAULT_SYMBOLS: u64 = 25;
const FILE_ROWS: usize = 100;
const GIT_ROWS: usize = 20;

/// Lists at most `max_changed_symbols` changed declarations (default 25), the
/// walked kinds first. A `line_shift` only moved and is not walked, so it is
/// counted on `change_counts` and listed only with `include_line_shifts`.
/// Witness rows name their node by id: the node itself is on
/// `impacted_nodes`. `response_detail: "full"` lists every row as the
/// analysis produced it; the totals are stated either way.
pub(in crate::operations::workflow) fn bound(
    report: &mut Value,
    args: &Value,
) -> Result<(), String> {
    let full = match optional_str(args, "response_detail")?.unwrap_or("compact") {
        "compact" => false,
        "full" => true,
        _ => return Err("response_detail must be compact or full".to_owned()),
    };
    let include_shifts = optional_bool(args, "include_line_shifts")?.unwrap_or(full);
    let explicit = optional_u64(args, "max_changed_symbols")?;
    let max = match explicit {
        Some(max) => usize::try_from(max).unwrap_or(usize::MAX),
        None if full => usize::MAX,
        None => usize::try_from(DEFAULT_SYMBOLS).unwrap_or(usize::MAX),
    };
    let symbols = report
        .get_mut("changed_symbols")
        .and_then(Value::as_array_mut)
        .map(std::mem::take)
        .unwrap_or_default();
    let total = symbols.len();
    let mut counts = BTreeMap::<String, u64>::new();
    for symbol in &symbols {
        *counts
            .entry(symbol["change"].as_str().unwrap_or_default().to_owned())
            .or_default() += 1;
    }
    let mut shown = symbols
        .into_iter()
        .filter(|symbol| include_shifts || symbol["change"] != "line_shift")
        .collect::<Vec<_>>();
    // Full detail without a cap keeps the analysis order.
    if !full || explicit.is_some() {
        shown.sort_by_key(|symbol| rank(symbol["change"].as_str().unwrap_or_default()));
    }
    shown.truncate(max);
    let listed = shown.len();
    if let Some(object) = report.as_object_mut() {
        object.insert("changed_symbols".to_owned(), json!(shown));
        object.insert("changed_symbols_total".to_owned(), json!(total));
        object.insert(
            "changed_symbols_truncated".to_owned(),
            json!(listed < total),
        );
        object.insert("change_counts".to_owned(), json!(counts));
    }
    let (files, changes) = if full {
        (usize::MAX, usize::MAX)
    } else {
        (FILE_ROWS, GIT_ROWS)
    };
    cap(report, "", "changed_files", files);
    cap(report, "/git", "changes", changes);
    name_witness_nodes(report, full);
    Ok(())
}

/// Walked edits first, then documentation-only edits, then pure moves.
fn rank(change: &str) -> u8 {
    match change {
        "doc_only" => 1,
        "line_shift" => 2,
        _ => 0,
    }
}

fn cap(report: &mut Value, parent: &str, key: &str, max: usize) {
    let Some(object) = report.pointer_mut(parent).and_then(Value::as_object_mut) else {
        return;
    };
    let Some(rows) = object.get_mut(key).and_then(Value::as_array_mut) else {
        return;
    };
    let total = rows.len();
    rows.truncate(max);
    object.insert(format!("{key}_total"), json!(total));
    object.insert(format!("{key}_truncated"), json!(total > max));
}

/// A `contains` witness only says that an impacted symbol's file holds it;
/// that file is on `impacted_nodes` and the symbol's own row is the witness,
/// so those rows are counted rather than listed. `full` keeps every row with
/// its node.
fn name_witness_nodes(report: &mut Value, full: bool) {
    let Some(object) = report.as_object_mut() else {
        return;
    };
    let Some(rows) = object
        .get_mut("impact_witnesses")
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    let total = rows.len();
    if full {
        object.insert("impact_witnesses_total".to_owned(), json!(total));
        object.insert("impact_witnesses_contains_omitted".to_owned(), json!(0));
        return;
    }
    rows.retain(|row| row["relation"] != "contains");
    for row in rows.iter_mut() {
        let Some(fields) = row.as_object_mut() else {
            continue;
        };
        if let Some(node) = fields.remove("node") {
            fields.insert("node_id".to_owned(), node["id"].clone());
        }
    }
    let listed = rows.len();
    object.insert("impact_witnesses_total".to_owned(), json!(total));
    object.insert(
        "impact_witnesses_contains_omitted".to_owned(),
        json!(total - listed),
    );
}

#[cfg(test)]
mod tests {
    use super::bound;
    use blazingly_json::json;

    fn report() -> blazingly_json::Value {
        json!({
            "changed_symbols": [
                {"id": "a", "change": "line_shift"},
                {"id": "b", "change": "doc_only"},
                {"id": "c", "change": "body"},
                {"id": "d", "change": "added"}
            ],
            "changed_files": ["x.rs", "y.rs"],
            "git": {"changes": [{"path": "x.rs"}, {"path": "y.rs"}]},
            "impact_witnesses": [{"seed": "c", "node": {"id": "n", "label": "n"}}]
        })
    }

    #[test]
    fn walked_changes_come_first_and_totals_stay_complete() {
        let mut shown = report();
        bound(&mut shown, &json!({"max_changed_symbols": 2})).unwrap();
        let ids = shown["changed_symbols"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["id"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(ids, ["c", "d"]);
        assert_eq!(shown["changed_symbols_total"], 4);
        assert_eq!(shown["changed_symbols_truncated"], true);
        assert_eq!(shown["change_counts"]["line_shift"], 1);
        assert_eq!(shown["changed_files_total"], 2);
        assert_eq!(shown["git"]["changes_total"], 2);
        assert_eq!(shown["impact_witnesses"][0]["node_id"], "n");
        assert!(shown["impact_witnesses"][0].get("node").is_none());
    }

    #[test]
    fn full_detail_keeps_every_row_in_analysis_order() {
        let mut full = report();
        bound(&mut full, &json!({"response_detail": "full"})).unwrap();
        let ids = full["changed_symbols"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["id"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(ids, ["a", "b", "c", "d"]);
        assert_eq!(full["changed_symbols_truncated"], false);
        assert_eq!(full["changed_files_truncated"], false);
        assert_eq!(full["git"]["changes_truncated"], false);
        assert_eq!(full["impact_witnesses"][0]["node"]["id"], "n");
        assert_eq!(full["impact_witnesses_contains_omitted"], 0);
        assert!(bound(&mut report(), &json!({"response_detail": "all"})).is_err());
    }

    #[test]
    fn line_shifts_are_listed_only_on_request() {
        let mut hidden = report();
        bound(&mut hidden, &json!({})).unwrap();
        assert_eq!(hidden["changed_symbols"].as_array().unwrap().len(), 3);
        assert_eq!(hidden["changed_symbols_truncated"], true);
        let mut listed = report();
        bound(&mut listed, &json!({"include_line_shifts": true})).unwrap();
        assert_eq!(listed["changed_symbols"].as_array().unwrap().len(), 4);
        assert_eq!(listed["changed_symbols_truncated"], false);
    }
}
