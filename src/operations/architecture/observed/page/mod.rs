//! One `detail: "full"` page of `architecture_inventory`. Every list is a
//! window of `max_results` rows at the cursor offset and states its total.
//! Compact rows (the default) keep the ids, counts and one evidence file pair
//! of each row; `response_detail: "full"` keeps every row as the analysis
//! produced it, provenance included. The hypotheses follow the same switch:
//! the bounded overview on a compact page, the unabridged section otherwise.

mod build;
mod window;

use blazingly_json::{Value, json};
use build::{brief_runners, slim_workspaces};
pub(super) use window::close;

/// Slices every list to the page at `offset`, shortens the rows unless
/// `full_rows`, and leaves the unpaged hypotheses to the first page.
pub(super) fn apply(
    report: &mut Value,
    max: usize,
    offset: usize,
    full_rows: bool,
) -> Result<window::Window, String> {
    let window = window::open(report, max, offset)?;
    if !full_rows {
        brief_couplings(report, "/edges");
        brief_couplings(report, "/internal_connectivity");
        slim_cycle_rows(report, max);
        drop_entity_keys(report);
        slim_workspaces(report, max);
        brief_runners(report);
        if let Some(section) = report.get_mut("architecture_hypotheses") {
            *section = super::overview::of(section);
        }
        // The same capture as the top-level input_capture, which is kept.
        if let Some(topology) = report
            .pointer_mut("/build_topology")
            .and_then(Value::as_object_mut)
        {
            topology.remove("input_capture");
        }
    }
    if offset > 0 {
        omit_repeated(report);
    }
    Ok(window)
}

/// The hypotheses are not paged: the first page carries all of them, so a
/// cursor page names them instead of repeating them.
fn omit_repeated(report: &mut Value) {
    let Some(object) = report.as_object_mut() else {
        return;
    };
    let omitted = ["architecture_hypotheses"]
        .into_iter()
        .filter(|key| object.remove(*key).is_some())
        .collect::<Vec<_>>();
    object.insert("repeated_sections_omitted".to_owned(), json!(omitted));
}

fn brief_couplings(report: &mut Value, pointer: &str) {
    let Some(rows) = report.pointer(pointer).and_then(Value::as_array).cloned() else {
        return;
    };
    let rows = rows.iter().map(brief_coupling).collect::<Vec<_>>();
    if let Some(slot) = report.pointer_mut(pointer) {
        *slot = json!(rows);
    }
}

fn brief_coupling(row: &Value) -> Value {
    let sample = row["evidence_sample"]
        .as_array()
        .and_then(|items| items.first());
    json!({
        "from": row["from"],
        "to": row["to"],
        "relation": row["relation"],
        "count": row["count"],
        "base_edge_indices": row["base_edge_indices"],
        "base_edge_indices_total": row["base_edge_indices_total"],
        "evidence_sample": sample.map(|item| json!({
            "source_file": item["source_file"],
            "target_file": item["target_file"]
        })).into_iter().collect::<Vec<_>>()
    })
}

fn slim_cycle_rows(report: &mut Value, max: usize) {
    rewrite(report, "/cycles/cyclic_scc", |row| slim_cycle_row(row, max));
    rewrite(report, "/cycles/condensation_components", |row| {
        count_members(row, max.min(MEMBERS_SHOWN))
    });
}

/// Members a condensation row still names; the rest are counted.
const MEMBERS_SHOWN: usize = 8;

fn rewrite(report: &mut Value, pointer: &str, map: impl Fn(Value) -> Value) {
    let Some(rows) = report.pointer(pointer).and_then(Value::as_array).cloned() else {
        return;
    };
    let rows = rows.into_iter().map(map).collect::<Vec<_>>();
    if let Some(slot) = report.pointer_mut(pointer) {
        *slot = json!(rows);
    }
}

fn count_members(mut row: Value, shown: usize) -> Value {
    let total = row
        .get("members")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    if let Some(members) = row.get_mut("members").and_then(Value::as_array_mut) {
        members.truncate(shown);
    }
    if let Some(object) = row.as_object_mut() {
        object.insert("members_total".to_owned(), json!(total));
    }
    row
}

fn slim_cycle_row(mut row: Value, max: usize) -> Value {
    cap_named(&mut row, "members", max.min(MEMBERS_SHOWN));
    cap_named(
        &mut row,
        "component_edge_witness",
        max.min(2 * MEMBERS_SHOWN),
    );
    brief_witnesses(&mut row);
    row
}

fn brief_witnesses(row: &mut Value) {
    let Some(items) = row
        .get("component_edge_witness")
        .and_then(Value::as_array)
        .cloned()
    else {
        return;
    };
    let items = items.iter().map(brief_witness).collect::<Vec<_>>();
    if let Some(object) = row.as_object_mut() {
        object.insert("component_edge_witness".to_owned(), json!(items));
    }
}

fn brief_witness(row: &Value) -> Value {
    let sample = row["evidence_sample"]
        .as_array()
        .and_then(|items| items.first());
    json!({
        "from": row["from"],
        "to": row["to"],
        "relation": row["relation"],
        "base_edge_indices": row["base_edge_indices"],
        "source_file": sample.map(|item| &item["source_file"]),
        "target_file": sample.map(|item| &item["target_file"])
    })
}

pub(super) fn cap_named(row: &mut Value, key: &str, max: usize) {
    let Some(array) = row.get(key).and_then(Value::as_array) else {
        return;
    };
    let total = array.len();
    if total <= max {
        return;
    }
    let kept = array.iter().take(max).cloned().collect::<Vec<_>>();
    if let Some(object) = row.as_object_mut() {
        object.insert(key.to_owned(), json!(kept));
        object.insert(format!("{key}_total"), json!(total));
        object.insert(format!("{key}_truncated"), json!(true));
    }
}

fn drop_entity_keys(report: &mut Value) {
    let Some(rows) = report
        .pointer("/components")
        .and_then(Value::as_array)
        .cloned()
    else {
        return;
    };
    let rows = rows
        .into_iter()
        .map(|mut row| {
            if let Some(object) = row.as_object_mut() {
                object.remove("entity_key");
            }
            row
        })
        .collect::<Vec<_>>();
    if let Some(slot) = report.pointer_mut("/components") {
        *slot = json!(rows);
    }
}
