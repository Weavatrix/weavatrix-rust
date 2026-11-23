//! The row window of a `detail: "full"` page. Every list is paged in step:
//! a page at offset `k` carries rows `k..k + max_results` of each list, so a
//! cursor reaches every row of every list, not only the edges.

use blazingly_json::{Value, json};

/// Lists paged beside `/edges`, which `facts` already sliced.
const LISTS: &[&str] = &[
    "/components",
    "/packages",
    "/internal_connectivity",
    "/build_topology/workspaces",
    "/build_topology/runners",
    "/build_topology/input_capture/excluded",
    "/input_capture/excluded",
    "/cycles/cyclic_scc",
    "/cycles/condensation_edge_list",
    "/cycles/condensation_components",
    "/cycles/dag_generations",
];

/// Lists `token_budget` may trim, in the order it trims them.
const TRIMMED: &[&str] = &[
    "/edges",
    "/internal_connectivity",
    "/cycles/cyclic_scc",
    "/cycles/condensation_edge_list",
    "/cycles/condensation_components",
    "/cycles/dag_generations",
    "/components",
    "/packages",
    "/build_topology/workspaces",
];

/// The page offset and, per list, how many rows the analysis produced.
pub(in super::super) struct Window {
    offset: usize,
    available: Vec<(&'static str, usize)>,
}

/// Slices every list to the page and states its total beside it.
pub(super) fn open(report: &mut Value, max: usize, offset: usize) -> Result<Window, String> {
    let edges = usize::try_from(report["edges_total"].as_u64().unwrap_or(0)).unwrap_or(usize::MAX);
    let mut available = vec![("/edges", edges)];
    for pointer in LISTS {
        if let Some(rows) = slice(report, pointer, offset, max) {
            available.push((pointer, rows));
        }
    }
    let longest = available.iter().map(|(_, rows)| *rows).max().unwrap_or(0);
    if offset > longest {
        return Err("edge_cursor is out of range".to_owned());
    }
    Ok(Window { offset, available })
}

fn slice(report: &mut Value, pointer: &str, offset: usize, max: usize) -> Option<usize> {
    let (parent, key) = pointer.rsplit_once('/')?;
    let object = report.pointer_mut(parent)?.as_object_mut()?;
    let rows = object.get_mut(key)?.as_array_mut()?;
    let produced = rows.len();
    let page = std::mem::take(rows)
        .into_iter()
        .skip(offset)
        .take(max)
        .collect::<Vec<_>>();
    *rows = page;
    // An analysis cap (cyclic SCCs past 50) already stated the larger total.
    object
        .entry(format!("{key}_total"))
        .or_insert_with(|| json!(produced));
    Some(produced)
}

/// Trims the page to `budget` and closes it. Following `next_edge_cursor`
/// always makes progress: a first page whose hypotheses leave no room for a
/// row drops them (`budget_omitted_sections`), and a page that still would
/// not advance keeps the first row of every list the budget emptied.
pub(in super::super) fn fit(report: &mut Value, window: &Window, budget: Option<usize>) {
    // Closed before the budget too, so the trim measures the page counters.
    close(report, window);
    let untrimmed = budget.map(|_| report.clone());
    crate::operations::token_budget::fit(report, budget, TRIMMED);
    close(report, window);
    let Some(untrimmed) = untrimmed else {
        return;
    };
    if stalled(report, window) && untrimmed.get("architecture_hypotheses").is_some() {
        let mut retry = untrimmed.clone();
        if let Some(object) = retry.as_object_mut() {
            object.remove("architecture_hypotheses");
            object.insert(
                "budget_omitted_sections".to_owned(),
                json!(["architecture_hypotheses"]),
            );
        }
        crate::operations::token_budget::fit(&mut retry, budget, TRIMMED);
        close(&mut retry, window);
        *report = retry;
    }
    if !stalled(report, window) {
        return;
    }
    let mut restored = 0_u64;
    for pointer in TRIMMED {
        let Some(first) = untrimmed
            .pointer(pointer)
            .and_then(Value::as_array)
            .and_then(|rows| rows.first())
        else {
            continue;
        };
        if let Some(rows) = report.pointer_mut(pointer).and_then(Value::as_array_mut)
            && rows.is_empty()
        {
            rows.push(first.clone());
            restored += 1;
        }
    }
    if let Some(dropped) = report
        .pointer("/token_budget/dropped_items")
        .and_then(Value::as_u64)
    {
        report["token_budget"]["dropped_items"] = json!(dropped.saturating_sub(restored));
    }
    close(report, window);
}

/// Whether the cursor this page hands out points back at the page itself.
fn stalled(report: &Value, window: &Window) -> bool {
    report["next_edge_cursor"]
        .as_str()
        .and_then(|cursor| cursor.rsplit_once(':'))
        .and_then(|(_, next)| next.parse::<usize>().ok())
        == Some(window.offset)
}

/// Runs after the token budget: names the lists that continue past this page,
/// sets the cursor that continues them and marks the page INCOMPLETE. A list
/// the budget cut resumes at its first dropped row, so a list the budget did
/// not cut can repeat rows on the next page; no row is skipped.
pub(in super::super) fn close(report: &mut Value, window: &Window) {
    let mut continued = Vec::new();
    let mut next: Option<usize> = None;
    for (pointer, produced) in &window.available {
        let Some(rows) = report.pointer(pointer).and_then(Value::as_array) else {
            continue;
        };
        let end = window.offset + rows.len();
        if end < *produced {
            continued.push(*pointer);
            next = Some(next.map_or(end, |earliest| earliest.min(end)));
        }
    }
    let edges = report["edges"].as_array().map_or(0, Vec::len);
    let edges_total = report["edges_total"].as_u64().unwrap_or(0);
    let analysis = report["analysis_id"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    report["edges_returned"] = json!(edges);
    report["edges_truncated"] = json!(((window.offset + edges) as u64) < edges_total);
    report["next_edge_cursor"] =
        next.map_or(Value::Null, |next| json!(format!("{analysis}:{next}")));
    if !continued.is_empty() {
        report["status"] = json!("INCOMPLETE");
    }
    report["page_truncated"] = json!(continued);
}
