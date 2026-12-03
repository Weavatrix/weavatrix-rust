//! Fit the public impact reply without separating a dependent from its witness.

use crate::operations::{health::is_non_product, token_budget};
use blazingly_json::{Value, json};
use std::collections::BTreeMap;

pub(super) fn apply(report: &mut Value, args: &Value) -> Result<(), String> {
    let Some(budget) = token_budget::requested(args)? else {
        return Ok(());
    };
    let room = token_budget::room(budget);
    let sizes = Sizes::new(report);
    sizes.annotate(report);
    let mut dropped = 0;
    for path in ["/git/changes", "/documentation"] {
        dropped += token_budget::fit_array(report, room, path, None);
    }
    if token_budget::estimate(report) > room {
        trim_dependents(report, room);
    }
    for path in ["/changed_files", "/unresolved_seeds"] {
        dropped += token_budget::fit_array(report, room, path, None);
    }
    while token_budget::estimate(report) > room && count(report, "/changed_symbols") > 1 {
        pop(report, "/changed_symbols");
        dropped += 1;
    }
    if token_budget::estimate(report) > room {
        trim_dependents_to(report, 0);
    }
    sizes.annotate(report);
    if token_budget::estimate(report) > room {
        return Err("token_budget is too small for the minimum change_impact reply".to_owned());
    }
    dropped += sizes.impacts - count(report, "/impacted_nodes");
    dropped += sizes.witnesses - count(report, "/impact_witnesses");
    token_budget::receipt(report, budget, dropped);
    Ok(())
}

fn trim_dependents(report: &mut Value, room: usize) {
    let witnesses = report["impact_witnesses"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| Some((witness_node(row)?, row)))
        .collect::<BTreeMap<_, _>>();
    let mut nodes = report["impacted_nodes"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    nodes.sort_by_key(|node| {
        let witness = node["id"].as_str().and_then(|id| witnesses.get(id));
        let non_product = node["span"]["file"]
            .as_str()
            .or_else(|| {
                (node["kind"] == "file")
                    .then(|| node["label"].as_str())
                    .flatten()
            })
            .is_some_and(is_non_product);
        (
            non_product,
            witness.is_none(),
            witness
                .and_then(|row| row["distance"].as_u64())
                .unwrap_or(u64::MAX),
            witness.is_none_or(|row| row["relation"] != "calls"),
        )
    });
    report["impacted_nodes"] = json!(nodes);
    while token_budget::estimate(report) > room && count(report, "/impacted_nodes") > 1 {
        trim_dependents_to(report, count(report, "/impacted_nodes") - 1);
    }
}

fn trim_dependents_to(report: &mut Value, keep: usize) {
    if let Some(nodes) = report["impacted_nodes"].as_array_mut() {
        nodes.truncate(keep);
    }
    let nodes = report["impacted_nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|node| node["id"].as_str().map(str::to_owned))
        .collect::<std::collections::BTreeSet<_>>();
    if let Some(rows) = report["impact_witnesses"].as_array_mut() {
        rows.retain(|row| witness_node(row).is_some_and(|id| nodes.contains(id)));
    }
}

fn witness_node(row: &Value) -> Option<&str> {
    row["node_id"]
        .as_str()
        .or_else(|| row["node"]["id"].as_str())
}

fn count(report: &Value, pointer: &str) -> usize {
    report
        .pointer(pointer)
        .and_then(Value::as_array)
        .map_or(0, Vec::len)
}

fn pop(report: &mut Value, pointer: &str) {
    if let Some(rows) = report.pointer_mut(pointer).and_then(Value::as_array_mut) {
        rows.pop();
    }
}

struct Sizes {
    impacts: usize,
    witnesses: usize,
    documentation: usize,
    unresolved: usize,
}

impl Sizes {
    fn new(report: &Value) -> Self {
        Self {
            impacts: count(report, "/impacted_nodes"),
            witnesses: count(report, "/impact_witnesses"),
            documentation: count(report, "/documentation"),
            unresolved: count(report, "/unresolved_seeds"),
        }
    }

    fn annotate(&self, report: &mut Value) {
        for (name, total) in [
            ("impacted_nodes", self.impacts),
            ("documentation", self.documentation),
            ("unresolved_seeds", self.unresolved),
        ] {
            report[format!("{name}_total").as_str()] = json!(total);
            report[format!("{name}_truncated").as_str()] =
                json!(count(report, &format!("/{name}")) < total);
        }
        report["impact_witnesses_budget_omitted"] =
            json!(self.witnesses - count(report, "/impact_witnesses"));
        for (pointer, field) in [
            ("", "changed_symbols"),
            ("", "changed_files"),
            ("/git", "changes"),
        ] {
            let path = format!("{pointer}/{field}");
            let total = report
                .pointer(&format!("{path}_total"))
                .and_then(Value::as_u64);
            if let Some(total) = total
                && let Some(parent) = report.pointer_mut(pointer)
            {
                let size = parent[field].as_array().map_or(0, Vec::len);
                parent[format!("{field}_truncated").as_str()] = json!((size as u64) < total);
            }
        }
    }
}
