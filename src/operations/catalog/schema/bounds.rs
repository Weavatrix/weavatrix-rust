//! Fields that bound an answer or opt into more of it. Each states its
//! default, so a caller can tell a capped list from the whole evidence.

use blazingly_json::{Value, json};

pub(super) fn documented(tool: &str, name: &str) -> Option<Value> {
    match (tool, name) {
        ("query_graph" | "get_dependents", "include_frontier") => Some(json!({
            "type": "boolean",
            "default": false,
            "description": "List the hops the node cap cut, as from and to node ids and the relation, at most 200. Without it omitted.count still counts every cut hop and omitted.listed is 0"
        })),
        ("query_graph", "max_nodes") => Some(json!({
            "type": "integer",
            "minimum": 0,
            "description": "Nodes the walk may add beyond its seeds (default 80 from exact seeds, 30 from a question). Seeds never count against it"
        })),
        ("get_dependents", "max_nodes") => Some(json!({
            "type": "integer",
            "minimum": 0,
            "description": "Most dependents returned (default 40). The seeds, every declaration of a path seed included, never count against it"
        })),
        ("get_dependents", "include_seeds") => Some(json!({
            "type": "boolean",
            "default": false,
            "description": "With a path seed, also list every seed declaration of that file. seed_count always counts them"
        })),
        ("change_impact", "max_changed_symbols") => Some(json!({
            "type": "integer",
            "minimum": 0,
            "description": "Most changed declarations listed (default 25), walked edits first. changed_symbols_total and change_counts count every one"
        })),
        ("change_impact", "include_line_shifts") => Some(json!({
            "type": "boolean",
            "default": false,
            "description": "Also list declarations that only moved (change line_shift). They are never walked and are always counted on change_counts"
        })),
        ("change_impact", "response_detail") => Some(json!({
            "type": "string",
            "enum": ["compact", "full"],
            "default": "compact",
            "description": "compact lists at most 100 changed_files and 20 git.changes rows, names each witness node by node_id and counts contains witnesses. full lists every changed file, git change and witness with its node, and every changed declaration line shifts included unless max_changed_symbols is set. Totals are on both"
        })),
        ("architecture_inventory", "response_detail") => Some(json!({
            "type": "string",
            "enum": ["compact", "full"],
            "default": "compact",
            "description": "Rows on a detail=full page. compact keeps ids, counts, base edge indices and one evidence file pair per edge, and at most 8 members per cycle row. full keeps every row as the analysis produced it: evidence samples with provenance, condition groups, histograms, entity keys and build records. The page window and totals are the same. Present key forces detail=full"
        })),
        ("verified_change", "detail") => Some(json!({
            "type": "string",
            "enum": ["summary", "full"],
            "default": "summary",
            "description": "summary keeps the verdict, blockers, edit contexts, data flow and test evidence, and shortens changeImpact, graphBaseline, architecture, audit, duplicates and apiContract to their states, counts and first rows. full returns every section as the checks produced it. The verdict always reads the complete checks"
        })),
        ("verified_change", "sections") => Some(json!({
            "type": "array",
            "items": {
                "type": "string",
                "enum": ["changeImpact", "graphBaseline", "architecture", "audit", "duplicates", "apiContract"]
            },
            "description": "Sections to return in full while the rest stay summarized"
        })),
        ("list_endpoints", "max_results") => Some(json!({
            "type": "integer",
            "minimum": 1,
            "maximum": 500,
            "default": 100,
            "description": "Endpoints on one page. endpoints_total counts every visible endpoint and next_cursor continues the list"
        })),
        ("list_endpoints", "cursor") => Some(json!({
            "type": "string",
            "description": "next_cursor from a previous page, format v1:<offset>"
        })),
        ("trace_endpoint", "response_detail") => Some(json!({
            "type": "string",
            "enum": ["compact", "full"],
            "default": "compact",
            "description": "compact nodes are id, label, kind, language and span, and edges are source, target, kind, coupling and line; full adds node attributes and edge provenance"
        })),
        ("god_nodes" | "list_communities" | "module_map", "top_n") => {
            Some(json!({"type": "integer", "minimum": 1}))
        }
        ("build_graph", "max_members") => {
            Some(json!({"type": "integer", "minimum": 1, "maximum": 2000}))
        }
        ("get_neighbors" | "find_references", "max_results") => {
            Some(json!({"type": "integer", "minimum": 1, "maximum": 500}))
        }
        ("semantic_link", "top_k") => Some(json!({
            "type": "integer",
            "minimum": 1,
            "description": "Most results (default 8): 1 to 30 hits for a query, links per vector with vectors"
        })),
        ("list_known_repos", "max_results") => Some(json!({
            "type": "integer",
            "minimum": 0,
            "maximum": 100,
            "default": 100,
            "description": "recent_requests rows, newest first. recent_requests_total counts the retained log"
        })),
        _ => None,
    }
}
