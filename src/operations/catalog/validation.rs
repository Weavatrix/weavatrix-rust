use blazingly_json::{Value, json};
use std::collections::BTreeSet;

/// Shared keys every tool accepts beside its own contract. `token_budget` is
/// one of them: an operation that cannot apply a budget answers in full and
/// records the budget as not applied instead of refusing the call.
pub(crate) const SHARED_ARGUMENT_KEYS: &[&str] = &[
    "output_format",
    "expected_repository",
    "repository",
    "agent",
    "token_budget",
];

/// Rejects every argument the catalog does not declare for `tool`.
///
/// The input schemas say `additionalProperties: false`; this is the same rule
/// at call time, so a misspelled or retired argument fails instead of being
/// answered as if it had been applied. The shared keys, `token_budget`
/// included, pass here and in every operation's own check, so the two never
/// disagree. A name the catalog does not define is left to the dispatcher,
/// which reports the unknown tool.
pub(crate) fn reject_undeclared_arguments(tool: &str, args: &Value) -> Result<(), String> {
    let Some(keys) = super::declared_arguments(tool) else {
        return Ok(());
    };
    reject_unknown_arguments(tool, args, &keys)
}

/// Rejects tool-specific keys that are not advertised for `tool`.
///
/// Shared keys always pass. MCP hosts may strip extras before delivery; this
/// still fails at call time when an unknown key reaches the engine.
pub(crate) fn reject_unknown_arguments(
    tool: &str,
    args: &Value,
    tool_keys: &[&str],
) -> Result<(), String> {
    let Some(object) = args.as_object() else {
        return Ok(());
    };
    let supported = tool_keys
        .iter()
        .chain(SHARED_ARGUMENT_KEYS.iter())
        .copied()
        .collect::<BTreeSet<_>>();
    for key in object.keys() {
        if supported.contains(key.as_str()) {
            continue;
        }
        let listed = supported.into_iter().collect::<Vec<_>>().join(", ");
        let retired = retired_argument(tool, key)
            .map(|reason| format!(" ({reason})"))
            .unwrap_or_default();
        return Err(format!(
            "unknown argument `{key}` for {tool}{retired}; supported: {listed}"
        ));
    }
    Ok(())
}

/// Arguments an earlier catalog advertised although the operation never read
/// them. They are refused like any unknown name; the reason tells a caller
/// that relied on them what the answer actually did.
fn retired_argument(tool: &str, key: &str) -> Option<&'static str> {
    Some(match (tool, key) {
        (
            "get_dependents" | "change_impact" | "inspect_symbol" | "context_bundle",
            "timeout_ms",
        ) => "it was never applied: no time limit is enforced",
        ("get_dependents" | "change_impact", "max_references") => {
            "it was never applied: max_nodes and depth bound the walk"
        }
        ("get_dependents", "include_container_importers") => {
            "it was never applied: the walk follows the coupling relations listed on the answer"
        }
        ("query_graph", "augment_seeds" | "context_filter" | "include_low_signal") => {
            "it was never applied: seeds come from seed_symbols, seed_files or the question"
        }
        ("context_bundle", "max_reexports" | "max_source_files" | "include_classified") => {
            "it was never applied: max_related, max_references and context_lines bound the bundle"
        }
        ("verified_change", "test_timeout_ms") => {
            "it was never applied: verified_change runs no tests"
        }
        ("run_audit", "changed_files") => {
            "it was never applied: findings are not filtered by file; base_ref with debt new keeps the findings a change introduced"
        }
        ("get_architecture_contract", "baseline_mode" | "confirm_token") => {
            "it was never applied: preview reads only candidate_contract"
        }
        ("agent_context" | "diagram_context", "task") => {
            "it was never applied: the same relations and fragments are selected for every task"
        }
        (
            "trace_api_contract",
            "client_names"
            | "client_wrappers"
            | "auto_discover_wrappers"
            | "max_impact_depth"
            | "max_affected_files"
            | "top_n",
        ) => "it was never applied: clients, the filters and the max_ bounds select the rows",
        ("trace_api_contract", "runtime_config") => {
            "it was never applied: it is not revision-bound evidence; use runtime_evidence_files"
        }
        _ => return None,
    })
}

/// Validates `output_format` when present. Invalid values must fail rather than
/// be ignored by hosts that only read the catalog enum.
pub(crate) fn require_valid_output_format(args: &Value) -> Result<(), String> {
    let Some(value) = args.get("output_format") else {
        return Ok(());
    };
    let Some(format) = value.as_str() else {
        return Err("output_format must be a string".to_owned());
    };
    if matches!(format, "text" | "json" | "structured") {
        return Ok(());
    }
    Err(format!(
        "invalid output_format {format:?}; expected text, json, or structured"
    ))
}

pub(super) fn is_integer(name: &str) -> bool {
    name.starts_with("max_")
        || name.starts_with("min_")
        || name.ends_with("_ms")
        || matches!(
            name,
            "depth"
                | "top_n"
                | "before"
                | "after"
                | "start_line"
                | "line"
                | "column"
                | "context_lines"
                | "months"
                | "token_budget"
                | "community_id"
                | "resolution"
                | "hub_degree"
                | "impact_depth"
                | "data_flow_depth"
                | "loop_depth_threshold"
                | "runtime_evidence_max_age_hours"
                | "page_size"
                | "per_item_limit"
        )
}

pub(super) fn enum_schema(tool: &str, name: &str) -> Option<Value> {
    let values = match (tool, name) {
        ("query_graph", "mode") => &["bfs", "dfs"][..],
        ("query_graph" | "shortest_path", "flow_direction") => &["forward", "backward", "both"],
        ("shortest_path", "path_kind") => &["calls", "dependency", "documentation"],
        ("list_communities" | "get_community", "view") => &["subsystems", "connectivity"],
        ("find_duplicates", "mode") => &["strict", "exact", "renamed", "near_miss"],
        ("semantic_link", "selection") => &["union", "mutual", "directed"],
        ("cross_repo_git", "action") => &["histories", "shared_commits", "diff"],
        ("get_architecture_contract", "action") => &["preview"],
        ("run_audit", "debt") => &["new", "existing", "all"],
        ("run_audit", "category") => &[
            "all",
            "diagnostics",
            "structure",
            "dependencies",
            "runtime",
            "tests",
        ],
        ("run_audit", "min_severity") => &["low", "medium", "high", "critical"],
        ("verified_change", "phase") => &["plan", "verify"],
        ("perf_attribution", "direction") => &["lower_is_better", "higher_is_better"],
        (
            "get_dependents" | "change_impact" | "select_tests" | "rebuild_graph" | "open_repo"
            | "inspect_symbol" | "context_bundle" | "verified_change",
            "precision",
        ) => &["graph"],
        ("n8n_trace" | "dify_trace" | "diagram_trace", "direction") => &["outgoing", "incoming"],
        ("trace_api_contract", "transport") => &["all", "http", "graphql", "grpc", "event"],
        ("trace_api_contract" | "get_neighbors", "response_detail") => &["compact", "full"],
        ("open_repo" | "rebuild_graph", "mode") => &["full", "no-tests", "tests-only"],
        _ => return None,
    };
    Some(json!({"type": "string", "enum": values}))
}
