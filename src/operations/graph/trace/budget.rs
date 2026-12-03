//! Keep the registration and handler while trimming a trace from its tail.

use crate::operations::token_budget;
use blazingly_json::{Value, json};
use std::collections::BTreeSet;

pub(super) fn apply(report: &mut Value, budget: usize) -> Result<(), String> {
    let room = token_budget::room(budget);
    let mut dropped = token_budget::fit_array(report, room, "/source_excerpts", None);
    for (pointer, key) in [
        ("/candidates", "candidates_total"),
        ("/available_endpoints", "available_endpoints_total"),
    ] {
        let removed = token_budget::fit_array(report, room, pointer, None);
        if removed > 0 {
            let total = count(report, pointer) + removed;
            set(report, key, json!(total));
            set(report, "has_more", json!(true));
            set(report, "truncated", json!(true));
            dropped += removed;
        }
    }
    let start = count(report, "/nodes");
    let floor = minimum_nodes(report);
    while count(report, "/nodes") > floor && token_budget::estimate(report) > room {
        dropped += drop_tail(report, floor);
        set(report, "state", json!("INCOMPLETE"));
        set(report, "has_more", json!(true));
        set(report, "truncated", json!(true));
        set(
            report,
            "completeness",
            json!({"complete": false, "reason": "token_budget cut the execution path"}),
        );
    }
    if count(report, "/nodes") < start {
        let omitted = report["omitted_count"].as_u64().unwrap_or(0);
        set(
            report,
            "omitted_count",
            json!(omitted + (start - count(report, "/nodes")) as u64),
        );
    }
    if token_budget::estimate(report) > room {
        return Err(format!(
            "token_budget {budget} is below the minimum endpoint and handler evidence; increase the budget or use compact detail"
        ));
    }
    token_budget::receipt(report, budget, dropped);
    Ok(())
}

fn minimum_nodes(report: &Value) -> usize {
    let Some(nodes) = report["nodes"].as_array() else {
        return 0;
    };
    let handlers = report.pointer("/handler/ids").and_then(Value::as_array);
    nodes
        .iter()
        .rposition(|node| handlers.is_some_and(|ids| ids.contains(&node["id"])))
        .map_or(nodes.len().min(1), |last| last + 1)
}

fn drop_tail(report: &mut Value, floor: usize) -> usize {
    let Some(nodes) = report.pointer_mut("/nodes").and_then(Value::as_array_mut) else {
        return 0;
    };
    let start = nodes.len();
    let count = if start > 32 { start / 2 } else { 1 };
    let rest = nodes.split_off(start.saturating_sub(count).max(floor));
    let removed = rest
        .iter()
        .filter_map(|node| node["id"].as_str())
        .collect::<BTreeSet<_>>();
    let edges = report
        .pointer_mut("/edges")
        .and_then(Value::as_array_mut)
        .map_or(0, |edges| {
            let start = edges.len();
            edges.retain(|edge| {
                ["source", "target"]
                    .iter()
                    .all(|key| edge[*key].as_str().is_none_or(|id| !removed.contains(id)))
            });
            start - edges.len()
        });
    rest.len() + edges
}

fn count(report: &Value, pointer: &str) -> usize {
    report
        .pointer(pointer)
        .and_then(Value::as_array)
        .map_or(0, Vec::len)
}

fn set(report: &mut Value, key: &str, value: Value) {
    if let Some(object) = report.as_object_mut() {
        object.insert(key.to_owned(), value);
    }
}
