//! Field descriptions of the navigation, occurrence, and health tools.

use blazingly_json::{Value, json};

pub(super) fn navigation_field(tool: &str, name: &str) -> Option<Value> {
    match (tool, name) {
        ("get_dependents", "path") => Some(json!({
            "type": "string",
            "description": "Repository-relative file. Seeds are the nodes in that file. Omit label to start from the file. With an ambiguous label, the file picks the declaration that lives there"
        })),
        ("get_dependents", "label") => Some(json!({
            "type": "string",
            "description": "Symbol label or exact graph id. Required when path is omitted"
        })),
        ("go_to_definition", "label") => Some(json!({
            "type": "string",
            "description": "Symbol label or exact graph id. One match resolves. Several matches return candidates and do not pick. Omit it when path, line, and column are set"
        })),
        ("git_history", "path") => Some(json!({
            "type": "string",
            "description": "Repository-relative file or directory. The commits are those that touch this path. Omit it for repository HEAD history. The default six-month window applies only when path is omitted or months is set"
        })),
        ("find_dead_code", "min_confidence") => Some(json!({
            "type": "integer",
            "minimum": 0,
            "maximum": 100,
            "description": "Evidence tiers: 25 = whole unreferenced file, 50 = exported symbol nothing reaches, 85 = private symbol nothing references. Bounded static analysis never reaches 100"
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
            "description": "Approximate output ceiling in tokens; relationships and related source trim first and the target symbol's own source is never dropped - a budget below the target itself is an explicit error"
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
            "description": "Also compare multi-line string payloads - inline SQL, templates, embedded scripts - which the code pass sees as a single token"
        })),
        ("find_duplicates", "include_declarative") => Some(json!({
            "type": "boolean",
            "default": true,
            "description": "High-recall by default; false suppresses data-only catalogs but retains model, schema, and contract clones"
        })),
        ("change_impact" | "select_tests", "target") => Some(json!({
            "type": "string",
            "description": "Deprecated alias for a single path in files; equivalent to files:[target]. Errors when both are present and disagree"
        })),
        ("list_communities" | "get_community", "view") => Some(json!({
            "type": "string",
            "enum": ["subsystems", "connectivity"],
            "default": "subsystems",
            "description": "subsystems is a derived directory projection that keeps weak bridges and shared utilities from merging modules; connectivity is the previous weak-component view"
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
            "description": "1-based source line of the occurrence to resolve"
        })),
        "column" => Some(json!({
            "type": "integer",
            "minimum": 1,
            "description": "1-based source column of the occurrence to resolve"
        })),
        "path" => Some(json!({
            "type": "string",
            "description": "Repository-relative file containing the occurrence"
        })),
        "scip_path" => Some(json!({
            "type": "string",
            "description": "Repository-relative SCIP index already on disk; never generated or spawned. Defaults to index.scip or .scip/index.scip when present"
        })),
        _ => None,
    }
}
