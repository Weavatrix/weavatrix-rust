//! Observed folders, packages, and typed edges. This is not a style label
//! and not the starter contract.

mod components;
mod cycles;
mod edges;
mod hypotheses;
mod overview;
mod packages;
mod page;
mod services;
mod summary;
mod topology;

use crate::engine::RepositoryState;
use crate::model::digest::sha3_256;
use crate::operations::{optional_str, optional_u64, reject_unknown_arguments};
use blazingly_json::{Value, json};

pub(super) fn attach(state: &RepositoryState, mut report: Value) -> Value {
    if let Some(object) = report.as_object_mut() {
        object.insert(
            "observed".to_owned(),
            summary::from_full(&facts(state, None).expect("unpaginated projection")),
        );
    }
    report
}

/// Rows per list on a `detail: "full"` page when `max_results` is omitted.
const FULL_PAGE: u64 = 50;

pub(super) fn report(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    reject_unknown_arguments(
        "architecture_inventory",
        args,
        &[
            "detail",
            "max_results",
            "edge_cursor",
            "response_detail",
            "token_budget",
            "repositories",
        ],
    )?;
    let paging = ["max_results", "edge_cursor", "response_detail"]
        .iter()
        .any(|key| args.get(*key).is_some());
    let detail = optional_str(args, "detail")?.unwrap_or(if paging { "full" } else { "summary" });
    if !matches!(detail, "summary" | "full") {
        return Err("detail must be summary or full".to_owned());
    }
    if detail == "summary" {
        if paging {
            return Err("summary does not page edges; use detail=full".to_owned());
        }
        let full = facts(state, Some((usize::MAX, None)))?;
        let mut report = summary::from_full(&full);
        let budget = crate::operations::token_budget::requested(args)?;
        crate::operations::token_budget::fit(
            &mut report,
            budget,
            &[
                "/coupling",
                "/cycle_candidates/samples",
                "/components",
                "/packages",
                "/build/runners",
            ],
        );
        if report["token_budget"]["dropped_items"]
            .as_u64()
            .is_some_and(|dropped| dropped > 0)
        {
            report["status"] = json!("INCOMPLETE");
        }
        services::attach(&mut report, args)?;
        return Ok(report);
    }
    full_page(state, args)
}

/// Every full answer is a page: each list is a window at the cursor offset and
/// states its total; `edge_cursor` continues every list, not only the edges.
fn full_page(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    let max = optional_u64(args, "max_results")?
        .unwrap_or(FULL_PAGE)
        .min(500) as usize;
    if max == 0 {
        return Err("max_results must be at least 1".to_owned());
    }
    let rows = optional_str(args, "response_detail")?.unwrap_or("compact");
    if !matches!(rows, "compact" | "full") {
        return Err("response_detail must be compact or full".to_owned());
    }
    let cursor = optional_str(args, "edge_cursor")?;
    let mut report = facts(state, Some((max, cursor)))?;
    let offset = usize::try_from(report["edge_offset"].as_u64().unwrap_or(0)).unwrap_or(0);
    let window = page::apply(&mut report, max, offset, rows == "full")?;
    report["detail"] = json!("full");
    report["response_detail"] = json!(rows);
    // Closed before the budget too, so the trim measures the page counters.
    page::close(&mut report, &window);
    let budget = crate::operations::token_budget::requested(args)?;
    crate::operations::token_budget::fit(
        &mut report,
        budget,
        &[
            "/edges",
            "/internal_connectivity",
            "/cycles/cyclic_scc",
            "/cycles/condensation_edge_list",
            "/cycles/condensation_components",
            "/cycles/dag_generations",
            "/components",
            "/packages",
            "/build_topology/workspaces",
        ],
    );
    page::close(&mut report, &window);
    if report["token_budget"]["dropped_items"]
        .as_u64()
        .is_some_and(|dropped| dropped > 0)
    {
        report["status"] = json!("INCOMPLETE");
    }
    services::attach(&mut report, args)?;
    Ok(report)
}

pub(crate) fn memberships(state: &RepositoryState) -> Vec<(String, String)> {
    components::collect(state, None)
        .into_iter()
        .map(|component| (component.path, component.id))
        .collect()
}

fn facts(state: &RepositoryState, page: Option<(usize, Option<&str>)>) -> Result<Value, String> {
    let capture = state.evidence().receipt();
    let (declaration, diagnostic) = match super::contract::load_optional(state) {
        Ok(value) => (value, None),
        Err(error) => (None, Some(error)),
    };
    let components = components::collect(state, declaration.as_ref());
    let relations = edges::collect(state, &components);
    let cycles = cycles::analyze(&components, &relations.cross)?;
    let build = crate::operations::build::model(state);
    let packages = packages::collect(&build);
    let architecture_hypotheses = hypotheses::analyze(
        state,
        &components,
        &relations.cross,
        &packages,
        capture.complete,
    );
    let total = relations.cross.len();
    // A cursor belongs to these captured graph facts, not just a revision name.
    let identity = sha3_256(
        &blazingly_json::to_vec(&json!({
            "components": components.iter().map(component_json).collect::<Vec<_>>(),
            "edges": relations.cross,
            "internal_connectivity": relations.internal
        }))
        .map_err(|error| error.to_string())?,
    );
    let (max, start) = if let Some((max, cursor)) = page {
        let start = if let Some(cursor) = cursor {
            let (hash, offset) = cursor.rsplit_once(':').ok_or("invalid edge_cursor")?;
            if hash != identity {
                return Err("edge_cursor belongs to another analysis".to_owned());
            }
            // Every list pages in step, so the offset may pass the last edge;
            // the page window refuses one past every list.
            offset.parse::<usize>().map_err(|_| "invalid edge_cursor")?
        } else {
            0
        };
        (max, start)
    } else {
        (200, 0)
    };
    let returned = relations
        .cross
        .iter()
        .skip(start)
        .take(max)
        .cloned()
        .collect::<Vec<_>>();
    let next = start.saturating_add(returned.len());
    let truncated = next < total;
    Ok(json!({
        "kind": "observed",
        "analysis_id": identity,
        "model": "structural directory fallback, typed graph edges, and evidence-bounded architecture hypotheses",
        "view": "structural_directory_fallback.v1",
        "status": if diagnostic.is_some() || !capture.complete || truncated || cycles["cyclic_scc_truncated"] == true || cycles["condensation_truncated"] == true {"INCOMPLETE"} else {"COMPLETE"},
        "analysis": {"coverage": "BOUNDED_OBSERVATION", "closed_world": false,
                     "discovered_relations_evaluated": true,
                     "unknowns_total": usize::from(diagnostic.is_some()) + capture.excluded.len()},
        "input_capture": capture,
        "diagnostics": diagnostic.into_iter().collect::<Vec<_>>(),
        "packages": packages,
        "architecture_hypotheses": architecture_hypotheses,
        "build_topology": crate::operations::build::architecture_topology(&build),
        "components": components.iter().map(component_json).collect::<Vec<_>>(),
        "edges": returned,
        "edge_offset": start,
        "edges_total": total,
        "edges_returned": next - start,
        "edges_truncated": truncated,
        "next_edge_cursor": truncated.then(|| format!("{identity}:{next}")),
        "internal_connectivity": relations.internal,
        "internal_connectivity_total": relations.internal.len(),
        "cycles": cycles
    }))
}

fn component_json(component: &components::Component) -> Value {
    let mut value = json!({
        "id": component.id,
        "entity_key": {"repository_id": component.repository_id,
                       "kind": "component_view", "canonical_relative_path": component.path,
                       "native_logical_key": "structural_directory_fallback.v1"},
        "path": component.path,
        "files": component.files.len(),
        "declared_ids": component.declared_ids,
        "view": "structural_directory_fallback.v1"
    });
    if let (Some(declared), Some(object)) = (&component.declared_id, value.as_object_mut()) {
        object.insert("declared_id".to_owned(), json!(declared));
    }
    value
}
