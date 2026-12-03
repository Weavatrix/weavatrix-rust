//! Field descriptions of the navigation, occurrence, and health tools.

use blazingly_json::{Value, json};

pub(super) fn navigation_field(tool: &str, name: &str) -> Option<Value> {
    match (tool, name) {
        ("get_dependents", "path") => Some(json!({
            "type": "string",
            "description": "Repository-relative file whose nodes seed the walk; it also picks an ambiguous label's declaration"
        })),
        ("get_dependents", "label") => Some(json!({
            "type": "string",
            "description": "Symbol label or exact graph id. Required when path is omitted"
        })),
        ("go_to_definition", "label") => Some(json!({
            "type": "string",
            "description": "Symbol label or exact graph id; omit it when path, line, and column are set"
        })),
        ("git_history", "path") => Some(json!({
            "type": "string",
            "description": "File or directory whose commits to list. The six-month default window applies only without path or with months"
        })),
        ("find_dead_code", "min_confidence") => Some(json!({
            "type": "integer",
            "minimum": 0,
            "maximum": 100,
            "description": "Tiers: 25 unreached file or unused export in a reachable file, 50 unreached export, 85 unreferenced private symbol"
        })),
        ("context_bundle" | "inspect_symbol", "max_references") => Some(json!({
            "type": "integer",
            "minimum": 1,
            "maximum": 500,
            "description": "Cap on returned relationship edges (default 50)"
        })),
        ("context_bundle", "token_budget") => Some(json!({
            "type": "integer",
            "minimum": 1,
            "description": "Output ceiling in tokens; never drops the target's own source (a smaller budget is an error)"
        })),
        ("module_map", "depth") => Some(json!({
            "type": "integer",
            "minimum": 1,
            "maximum": 8,
            "description": "Directory depth that defines one module (default 1: top-level folders)"
        })),
        ("find_duplicates", "include_strings") => Some(json!({
            "type": "boolean",
            "default": false,
            "description": "Also compare multi-line strings such as inline SQL, templates, or scripts"
        })),
        ("find_duplicates", "include_declarative") => Some(json!({
            "type": "boolean",
            "default": true,
            "description": "High-recall by default; false suppresses data-only catalogs but retains model, schema, and contract clones"
        })),
        ("change_impact" | "select_tests", "target") => Some(json!({
            "type": "string",
            "description": "Deprecated alias of files:[target]; an error when both disagree"
        })),
        ("select_tests", "detail") => Some(json!({
            "type": "string",
            "enum": ["candidates", "plan"],
            "default": "candidates",
            "description": "plan returns five tests by default with static call witnesses and unresolved symbols; candidates keeps the broader file and naming evidence"
        })),
        ("list_communities" | "get_community", "view") => Some(json!({
            "type": "string",
            "enum": ["subsystems", "connectivity"],
            "default": "subsystems",
            "description": "subsystems: directories merged by modularity over coupled file pairs, where weak bridges and shared utilities do not merge modules; connectivity: weak components"
        })),
        ("shortest_path", "path_kind") => Some(json!({
            "type": "string",
            "enum": ["calls", "dependency", "documentation"],
            "description": "Restrict hop relations. A mixed found path is never an execution chain"
        })),
        _ => None,
    }
}

pub(super) fn occurrence_field(tool: &str, name: &str) -> Option<Value> {
    if !matches!(
        tool,
        "go_to_definition" | "find_references" | "inspect_symbol" | "context_bundle"
    ) {
        return None;
    }
    match name {
        "line" => Some(json!({
            "type": "integer",
            "minimum": 1,
            "description": "1-based line of the occurrence"
        })),
        "column" => Some(json!({
            "type": "integer",
            "minimum": 1,
            "description": "1-based column of the occurrence"
        })),
        "path" => Some(json!({
            "type": "string",
            "description": "Repository-relative file of the occurrence"
        })),
        "scip_path" => Some(json!({
            "type": "string",
            "description": "Existing SCIP index, never generated; default index.scip or .scip/index.scip"
        })),
        _ => None,
    }
}
