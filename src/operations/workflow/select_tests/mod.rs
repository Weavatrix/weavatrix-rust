//! Static test selection: the suites a change most plausibly needs to run.

mod arms;
mod dispatch;
mod rank;
mod signals;
mod walk;

use super::change;
use crate::engine::RepositoryState;
use crate::operations::health::is_test_suite;
use crate::operations::{optional_str, optional_u64};
use blazingly_json::{Value, json};
use dispatch::{Dispatch, FileSymbols};
use rank::Selected;
use signals::Suites;
use std::collections::BTreeSet;

/// Most dispatch keys and unindexed files one answer lists.
const LISTED: usize = 50;

pub(in crate::operations) fn select_tests(
    state: &RepositoryState,
    args: &Value,
) -> Result<Value, String> {
    crate::operations::reject_unknown_arguments(
        "select_tests",
        args,
        &[
            "base",
            "base_ref",
            "head_ref",
            "diff",
            "files",
            "target",
            "depth",
            "max_nodes",
            "max_tests",
            "precision",
            "detail",
        ],
    )?;
    crate::operations::require_graph_precision(args)?;
    match args["detail"].as_str().unwrap_or("candidates") {
        "plan" => return change::plan_only(state, args),
        "candidates" => {
            let _ = optional_str(args, "detail")?;
        }
        _ => return Err("detail must be candidates or plan".to_owned()),
    }
    // A base written `A..B` is base `A` with head_ref `B`.
    let expanded = crate::operations::history::expand_range_args(args)?;
    let args = expanded.as_ref().unwrap_or(args);
    let files = changed_files(state, args)?;
    let depth = optional_u64(args, "depth")?.unwrap_or(6).clamp(1, 6);
    let max_nodes = usize::try_from(optional_u64(args, "max_nodes")?.unwrap_or(1_000))
        .unwrap_or(1_000)
        .clamp(1, 2_000);
    let max_tests = usize::try_from(optional_u64(args, "max_tests")?.unwrap_or(100))
        .unwrap_or(100)
        .clamp(1, 500);

    let symbols = FileSymbols::new(state);
    let suites = Suites::new(state);
    let mut selected = Selected::default();
    let mut cuts = BTreeSet::new();
    let mut keys = Vec::new();
    let mut unindexed = Vec::new();
    for file in &files {
        if is_test_suite(file) {
            selected.record(file, json!({"kind": "changed_test", "via": file}), 0);
            continue;
        }
        let previous = selected.strong_reasons();
        signals::in_file_tests(state, &symbols, &mut selected, file);
        signals::by_name(&suites, &mut selected, file);
        let dispatch = dispatch::analyze(state, &symbols, file, depth, max_nodes * 4);
        if dispatch.cut {
            cuts.insert("max_symbols");
        }
        let walk = walk::Bounds {
            depth,
            max_nodes,
            blocked: &dispatch.hub_files,
        };
        if !by_dependents(state, &mut selected, file, &walk, &dispatch, &mut cuts) {
            unindexed.push(file.clone());
        }
        signals::by_dispatch_key(&suites, &mut selected, file, &dispatch);
        let allow_mention_only = selected.strong_reasons() == previous;
        signals::by_module_mention(&suites, &mut selected, file, allow_mention_only);
        record_keys(&mut keys, file, dispatch);
    }

    let ranked = selected.rank(max_tests);
    if ranked.tests.len() < ranked.selected_total || ranked.weak_tests.len() < ranked.weak_total {
        cuts.insert("max_tests");
    }
    let complete = cuts.is_empty();
    Ok(json!({
        "status": if complete { "COMPLETE" } else { "INCOMPLETE" },
        "limits": cuts.into_iter().collect::<Vec<_>>(),
        "changed_files": files,
        "tests": ranked.tests,
        "selected_total": ranked.selected_total,
        "weak_tests": ranked.weak_tests,
        "weak_total": ranked.weak_total,
        "dispatch_keys": keys.iter().take(LISTED).collect::<Vec<_>>(),
        "dispatch_keys_total": keys.len(),
        "unindexed_files": unindexed.iter().take(LISTED).collect::<Vec<_>>(),
        "unindexed_total": unindexed.len(),
        "precision": "graph",
        "semantic_precision": "BOUNDED_STATIC",
        "coverage_evidence": {
            "present": false,
            "reason": "selection is static: runner naming, in-file tests, reverse dependencies, dispatch keys and parent-module mentions in test source; no measured per-test coverage was consumed"
        }
    }))
}

/// The snapshot's captured text of `path`, or the file on disk for the
/// languages the snapshot does not capture.
fn source_text(state: &RepositoryState, path: &str) -> Option<String> {
    match state.evidence().text(path) {
        Some(text) => Some(text.to_owned()),
        None => std::fs::read_to_string(state.root().join(path)).ok(),
    }
}

/// The files of the change: the explicit list, the git range, or the worktree.
fn changed_files(state: &RepositoryState, args: &Value) -> Result<Vec<String>, String> {
    let requested = change::explicit_changed_files(args)?;
    if optional_str(args, "head_ref")?.is_none() {
        return Ok(change::worktree_changes(state, args, requested)?.1);
    }
    let git = crate::operations::history::changes(state, args)?;
    Ok(requested.unwrap_or_else(|| {
        git["changes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|change| change["path"].as_str().map(str::to_owned))
            .collect()
    }))
}

/// Suites the reverse walk reaches. When the change sits under a dispatch
/// hub, a suite the walk reaches only through the hub's file, and whose
/// declarations do not reach the change without crossing a hub, is a
/// `hub_dependent`: it reaches the change only if it names a reaching key,
/// which `dispatch_key` records. A suite only the symbol walk reaches is a
/// dependent too. `false` when the file is not in the graph.
fn by_dependents(
    state: &RepositoryState,
    selected: &mut Selected,
    file: &str,
    bounds: &walk::Bounds,
    dispatch: &Dispatch,
    cuts: &mut BTreeSet<&'static str>,
) -> bool {
    let open = walk::Bounds {
        depth: bounds.depth,
        max_nodes: bounds.max_nodes,
        blocked: &BTreeSet::new(),
    };
    let Some(reached) = walk::reverse(state, file, &open) else {
        return false;
    };
    cuts.extend(reached.cuts.iter().copied());
    let direct = if bounds.blocked.is_empty() {
        None
    } else {
        walk::reverse(state, file, bounds).map(|walk| walk.labels)
    };
    for (label, distance) in &reached.labels {
        if !is_test_suite(label) {
            continue;
        }
        let reason = match direct.as_ref() {
            Some(direct)
                if !direct.contains_key(label) && !dispatch.reached_files.contains_key(label) =>
            {
                json!({
                "kind": "hub_dependent",
                "via": file,
                "distance": distance,
                "hubs": bounds.blocked.iter().collect::<Vec<_>>()
                })
            }
            _ => json!({"kind": "dependent", "via": file, "distance": distance}),
        };
        selected.record(label, reason, *distance);
    }
    for (label, distance) in &dispatch.reached_files {
        if is_test_suite(label) && !reached.labels.contains_key(label) {
            selected.record(
                label,
                json!({"kind": "dependent", "via": file, "distance": distance}),
                *distance,
            );
        }
    }
    true
}

/// One listed row per dispatch key across the change, first sighting kept.
fn record_keys(keys: &mut Vec<Value>, file: &str, dispatch: Dispatch) {
    for key in dispatch.keys {
        if keys.iter().any(|known| known["key"] == key.key.as_str()) {
            continue;
        }
        keys.push(json!({
            "key": key.key,
            "hub": key.hub,
            "via": key.via,
            "distance": key.distance,
            "changed": file
        }));
    }
}
