//! Field schemas whose meaning a caller cannot infer from the name alone.

use super::domain_descriptions::domain_field;
use super::navigation_descriptions::{navigation_field, occurrence_field};
use blazingly_json::{Value, json};

/// Fields of the measurement-attribution operation, whose meaning depends on
/// the caller's own harness rather than on anything the engine measured.
fn measurement_field(name: &str) -> Option<Value> {
    match name {
        "measurements_file" => Some(json!({
            "type": "string",
            "description": "Repository-relative TSV or CSV; # rows are ignored, rows without a finite metric are reported as skipped"
        })),
        "metric" => Some(json!({
            "type": "string",
            "description": "Column of the measured number, such as nanoseconds per operation"
        })),
        "revision_column" => Some(json!({
            "type": "string",
            "default": "commit",
            "description": "Column of each measurement's Git revision; unresolvable ones are skipped"
        })),
        "min_delta_percent" => Some(json!({
            "type": "integer",
            "minimum": 0,
            "description": "Steps inside this relative band are flat; use a repeated revision's noise floor"
        })),
        "max_revisions" => Some(json!({
            "type": "integer",
            "minimum": 2,
            "description": "Most recent measurements walked (default 12)"
        })),
        _ => None,
    }
}

/// The documented schema for one field, when its behaviour needs stating.
pub(super) fn documented(tool: &str, name: &str) -> Option<Value> {
    if tool == "git_fetch" {
        return git_fetch_field(name);
    }
    if tool == "ci_protection" && name == "files" {
        return Some(json!({
            "type": "array",
            "items": {"type": "string"},
            "description": "Repository paths to bind; the git diff is not read"
        }));
    }
    if tool == "architecture_inventory" && name == "detail" {
        return Some(json!({
            "type": "string",
            "enum": ["summary", "full"],
            "default": "summary",
            "description": "summary: bounded hypotheses and graph overview; full: the paged evidence graph. max_results or edge_cursor implies full"
        }));
    }
    if tool == "architecture_inventory" && name == "edge_cursor" {
        return Some(json!({
            "type": "string",
            "description": "next_edge_cursor of a detail=full page, bound to the captured graph; continues every list in step. Not for summary"
        }));
    }
    if tool == "architecture_inventory" && name == "max_results" {
        return Some(json!({
            "type": "integer",
            "minimum": 1,
            "maximum": 500, "default": 50,
            "description": "Rows per list on a detail=full page; each list states its _total and page_truncated names those that continue. Forces detail=full; an error with summary"
        }));
    }
    if name == "token_budget" && tool != "context_bundle" {
        return Some(json!({
            "type": "integer",
            "minimum": 1,
            "description": "Token ceiling (bytes / 4); trims tail rows"
        }));
    }
    if name == "relation_filter" {
        return Some(json!({
            "oneOf": [
                {"type": "string"},
                {"type": "array", "items": {"type": "string"}}
            ]
        }));
    }
    if tool == "graph_diff" && name == "detail" {
        return Some(json!({
            "type": "string",
            "enum": ["file_pairs", "edges"],
            "default": "file_pairs",
            "description": "file_pairs aggregates churn by file pair and relation; edges adds per-edge provenance"
        }));
    }
    if tool == "perf_attribution"
        && let Some(schema) = measurement_field(name)
    {
        return Some(schema);
    }
    if let Some(schema) = occurrence_field(tool, name) {
        return Some(schema);
    }
    domain_field(tool, name).or_else(|| tool_field(tool, name))
}

fn git_fetch_field(name: &str) -> Option<Value> {
    match name {
        "url" => Some(json!({
            "type": "string",
            "description": "https, http, ssh, git, or file URL, git@host:path, or an absolute local path; a trailing .git is the same cache entry"
        })),
        "ref" => Some(json!({
            "type": "string",
            "description": "Branch, tag, or commit to fetch. Omit it to fetch the remote HEAD. Depth is always 1"
        })),
        _ => None,
    }
}

fn tool_field(tool: &str, name: &str) -> Option<Value> {
    if let Some(schema) = hot_path_field(name)
        && tool == "hot_path_review"
    {
        return Some(schema);
    }
    if let Some(schema) = trace_endpoint_field(name)
        && tool == "trace_endpoint"
    {
        return Some(schema);
    }
    match (tool, name) {
        ("run_audit", "include_tests") => Some(json!({
            "type": "boolean",
            "default": true,
            "description": "Attach supplied test evidence (default true); tests never run"
        })),
        ("run_audit", "test_evidence") => Some(json!({
            "type": "object",
            "description": "Inline weavatrix.test-evidence.v1 object; exclusive with test_evidence_path"
        })),
        ("run_audit", "test_evidence_path") => Some(json!({
            "type": "string",
            "description": "Repository-relative weavatrix.test-evidence.v1 file; exclusive with test_evidence"
        })),
        ("semantic_link", "query") => Some(json!({
            "type": "string",
            "description": "Phrase to rank; omit it only with non-empty vectors"
        })),
        ("semantic_link", "vectors") => Some(json!({
            "type": "array",
            "description": "Caller embeddings: node (graph id) and values per row. An empty array without query is an error",
            "items": {
                "type": "object",
                "required": ["node", "values"],
                "properties": {
                    "node": {"type": "string"},
                    "values": {"type": "array", "items": {"type": "number"}}
                }
            }
        })),
        ("change_impact", "max_nodes") => Some(json!({
            "type": "integer",
            "minimum": 0,
            "description": "Combined impacted-node cap over every seed, file_scope included (default 40); production callers before tests"
        })),
        _ => navigation_field(tool, name),
    }
}

fn trace_endpoint_field(name: &str) -> Option<Value> {
    match name {
        "match" => Some(json!({
            "type": "string",
            "enum": ["exact", "prefix", "suffix"],
            "default": "exact",
            "description": "How path compares to the route; exact refuses prefix or suffix shortcuts"
        })),
        "handler_file" => Some(json!({
            "type": "string",
            "description": "Repo-relative file or unambiguous suffix that must expose the route"
        })),
        "method" => Some(json!({
            "type": "string",
            "description": "Normalized exact HTTP method such as GET or POST; partial prefixes like PO do not match POST"
        })),
        _ => None,
    }
}

fn hot_path_field(name: &str) -> Option<Value> {
    match name {
        "min_score" => Some(json!({
            "type": "integer",
            "minimum": 0,
            "description": "Floor on score = complexity_cost x (1 + resolved call fan-in), where complexity_cost = extent lines + 3 x cyclomatic + 10 x loop nesting"
        })),
        "cyclomatic_threshold" => Some(json!({
            "type": "integer",
            "minimum": 0,
            "description": "Only functions with at least this many branch decisions"
        })),
        "call_threshold" => Some(json!({
            "type": "integer",
            "minimum": 0,
            "description": "Only functions with at least this many resolved call sites targeting them"
        })),
        "loop_depth_threshold" => Some(json!({
            "type": "integer",
            "minimum": 0,
            "description": "Only functions whose deepest loop nesting reaches this depth"
        })),
        _ => None,
    }
}
