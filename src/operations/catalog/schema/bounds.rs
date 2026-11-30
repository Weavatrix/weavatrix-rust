//! Fields that bound an answer or opt into more of it. Each states its
//! default, so a caller can tell a capped list from the whole evidence.

use blazingly_json::{Value, json};

pub(super) fn documented(tool: &str, name: &str) -> Option<Value> {
    match (tool, name) {
        ("query_graph" | "get_dependents", "include_frontier") => Some(json!({
            "type": "boolean",
            "default": false,
            "description": "List up to 200 hops the node cap cut (from, to, relation); omitted.count always counts them"
        })),
        ("query_graph", "max_nodes") => Some(json!({
            "type": "integer",
            "minimum": 0,
            "description": "Nodes added beyond the seeds (default 80 from exact seeds, 30 from a question)"
        })),
        ("get_dependents", "max_nodes") => Some(json!({
            "type": "integer",
            "minimum": 0,
            "description": "Most dependents returned (default 40); seeds never count"
        })),
        ("get_dependents", "include_seeds") => Some(json!({
            "type": "boolean",
            "default": false,
            "description": "List a path seed's declarations; seed_count always counts them"
        })),
        ("change_impact", "max_changed_symbols") => Some(json!({
            "type": "integer",
            "minimum": 0,
            "description": "Changed declarations listed (default 25); changed_symbols_total counts all"
        })),
        ("change_impact", "include_line_shifts") => Some(json!({
            "type": "boolean",
            "default": false,
            "description": "Also list declarations that only moved (line_shift); always counted, never walked"
        })),
        ("change_impact", "response_detail") => Some(json!({
            "type": "string",
            "enum": ["compact", "full"],
            "default": "compact",
            "description": "full lists every changed file, git change, and witness with its node, and every changed declaration (line shifts included) unless max_changed_symbols is set; totals are on both"
        })),
        ("architecture_inventory", "response_detail") => Some(json!({
            "type": "string",
            "enum": ["compact", "full"],
            "default": "compact",
            "description": "Row shape on a detail=full page: compact keeps ids, counts, base edge indices, one evidence file pair per edge, and 8 members per cycle; full keeps every row with provenance. Present key forces detail=full"
        })),
        ("verified_change", "detail") => Some(json!({
            "type": "string",
            "enum": ["summary", "full"],
            "default": "summary",
            "description": "summary shortens changeImpact, graphBaseline, architecture, audit, duplicates, and apiContract to states, counts, and first rows; full returns them as produced"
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
        _ => report_bound(tool, name),
    }
}

/// Caps on the members and rows of a structural report.
fn report_bound(tool: &str, name: &str) -> Option<Value> {
    match (tool, name) {
        ("build_graph", "max_members") => Some(json!({
            "type": "integer",
            "minimum": 1,
            "maximum": 2000,
            "default": 500,
            "description": "Members shown, 1 to 2000 (another value is an error). Passing it also slims each member to 4 targets, 8 dependencies and 4 modules; the applied cap is echoed as max_members"
        })),
        ("shortest_path", "max_hops") => Some(json!({
            "type": "integer",
            "minimum": 0,
            "default": 8,
            "description": "Longest path followed, in hops (0 follows none). A search that stops here says MAX_HOPS in stop_reason and stop_detail"
        })),
        ("shortest_path", "max_edges") => Some(json!({
            "type": "integer",
            "minimum": 1,
            "default": 1_000_000,
            "description": "Most edges the search may examine, kept or not (0 is an error); an undirected walk sees each edge from both ends. A search that stops here says MAX_EDGES in stop_reason and stop_detail, with edges_examined"
        })),
        ("verify_architecture", "max_results") => Some(json!({
            "type": "integer",
            "minimum": 0,
            "default": 50,
            "description": "Rows kept in each verdict list beside its _total; 0 returns every row"
        })),
        _ => None,
    }
}
