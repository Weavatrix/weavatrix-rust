use crate::engine::RepositoryState;
use crate::operations::occurrence::{InspectSubject, inspect_subject};
#[cfg(feature = "search")]
use crate::operations::{arg_str, optional_bool};
use crate::operations::{optional_str, optional_u64};
use blazingly_json::{Value, json};

#[cfg(feature = "search")]
mod budget;
#[cfg(feature = "search")]
#[path = "excerpt.rs"]
mod search_excerpt;
#[cfg(feature = "search")]
#[path = "index.rs"]
mod source_index;
#[cfg(feature = "search")]
use search_excerpt::render_search_match;

mod read;

use read::node_excerpt;
pub use read::read_source;

#[cfg(feature = "search")]
pub fn search(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    use weavatrix_search::{SearchOptions, SearchQuery};

    let query = if optional_bool(args, "is_regex")?.unwrap_or(false) {
        SearchQuery::regex(arg_str(args, "query")?)
    } else {
        SearchQuery::literal(arg_str(args, "query")?)
    };
    let max = usize::try_from(optional_u64(args, "max_results")?.unwrap_or(40)).unwrap_or(40);
    let context = |key: &str| -> Result<usize, String> {
        Ok(usize::try_from(optional_u64(args, key)?.unwrap_or(0)).unwrap_or(usize::MAX))
    };
    let options = SearchOptions::default()
        .with_context(context("before")?, context("after")?)
        .with_max_results(max);
    let glob = optional_str(args, "glob")?;
    let budget = super::token_budget::requested(args)?;
    let report = source_index::execute(state, query, &options, glob)?;
    let total_matching_lines = report.matching_lines;
    let total_occurrences = report.occurrences;
    let total_files_with_matches = report.files_with_matches;
    let retained_matches = report.matches.len();
    let returned_matches = retained_matches.min(max);
    let truncated = report.truncated || retained_matches > max;
    let line_limit = budget.map(|tokens| tokens.saturating_mul(2).clamp(64, 256));
    let mut rendered = json!({
        "backend": format!("{:?}", report.backend).to_ascii_lowercase(),
        "matches": report.matches.into_iter().take(max)
            .map(|item| render_search_match(item, line_limit)).collect::<Vec<_>>(),
        "totals": {
            "matching_lines": total_matching_lines,
            "occurrences": total_occurrences,
            "files_with_matches": total_files_with_matches,
            "returned_matches": returned_matches
        },
        "files_searched": report.files_searched,
        "bytes_searched": report.bytes_searched,
        "truncated": truncated,
        "warnings": report.warnings.into_iter().map(|warning| json!({
            "path": warning.path,
            "kind": format!("{:?}", warning.kind).to_ascii_lowercase(),
            "message": warning.message
        })).collect::<Vec<_>>()
    });
    let first = rendered["matches"].get(0).cloned();
    super::token_budget::fit(&mut rendered, budget, &["/matches"]);
    budget::account(
        &mut rendered,
        budget.is_some(),
        first,
        (truncated, returned_matches),
    );
    if glob.is_some()
        && truncated
        && let Some(object) = rendered.as_object_mut()
    {
        // With a glob the totals are recounted from the retained matches,
        // so a cut leaves them a lower bound.
        object.insert("totals_exact".to_owned(), json!(false));
    }
    Ok(rendered)
}

#[cfg(not(feature = "search"))]
pub fn search(_state: &RepositoryState, _args: &Value) -> Result<Value, String> {
    Err("search capability is not compiled".to_owned())
}

pub fn inspect(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    crate::operations::require_graph_precision(args)?;
    let index = match inspect_subject(state, args)? {
        InspectSubject::Unresolved(report) => return Ok(report),
        InspectSubject::Node(index) => index,
    };
    let node = state.node(index)?;
    let max_references = optional_u64(args, "max_references")?;
    if max_references.is_some_and(|value| value == 0 || value > 500) {
        return Err("max_references must be between 1 and 500".to_owned());
    }
    let neighbor_args = max_references.map_or_else(
        || json!({"label": node.id.as_str()}),
        |max| json!({"label": node.id.as_str(), "max_results": max}),
    );
    let relationships = super::graph::neighbors(state, &neighbor_args)?;
    let context_lines = optional_u64(args, "context_lines")?.unwrap_or(8);
    let source = node
        .span
        .as_ref()
        .map(|_| node_excerpt(state, node.id.as_str(), context_lines, context_lines))
        .transpose()?;
    Ok(json!({
        "state": "RESOLVED",
        "node": node,
        "relationships": relationships,
        "source": source,
        "precision": "parser_plus_graph",
        "semantic_precision": "BOUNDED_STATIC"
    }))
}

pub fn context(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    let mut inspection = inspect(state, args)?;
    if inspection.get("state").and_then(Value::as_str) == Some("UNRESOLVED") {
        return Ok(json!({
            "inspection": inspection,
            "related_source": [],
            "bounded": true
        }));
    }
    let related =
        usize::try_from(optional_u64(args, "max_related")?.unwrap_or(10)).unwrap_or(usize::MAX);
    let id = inspection
        .pointer("/node/id")
        .and_then(Value::as_str)
        .ok_or_else(|| "resolved inspection is missing a node id".to_owned())?
        .to_owned();
    let index = state.resolve_node(&id)?;
    if let Some(node) = state.graph().node_at(index)
        && let Some(object) = inspection.as_object_mut()
    {
        object.insert("node".to_owned(), super::graph::compact_node(node));
    }
    let intent = optional_str(args, "intent")?;
    if let Some(other) = intent
        .filter(|value| !matches!(*value, "callers" | "callees" | "imports" | "types" | "why"))
    {
        return Err(format!(
            "intent must be callers, callees, imports, types, or why, not {other:?}"
        ));
    }
    let mut sources = Vec::new();
    let mut categories = Vec::new();
    for pick in super::graph::pick_related(state, index, &id, related, intent) {
        let Some(node) = state.graph().node(&pick.other_id) else {
            continue;
        };
        if let Some(span) = node.span.as_ref()
            && let Ok(source) = read::related_excerpt(state, span)
        {
            sources.push(source);
            categories.push(json!({
                "id": node.id,
                "category": pick.category,
                "relation": pick.edge.kind
            }));
        }
    }
    let budget = super::token_budget::requested(args)?;
    let mut report = json!({
        "inspection": inspection,
        "related_source": sources,
        "related_categories": categories,
        "bounded": true
    });
    // The target node and its own source are never trimmed: a bundle that
    // drops its subject to keep its periphery answers the wrong question.
    super::token_budget::fit_with_companion(
        &mut report,
        budget,
        &["/inspection/relationships/neighbors", "/related_source"],
        Some(("/related_source", "/related_categories")),
    );
    if let Some(budget) = budget {
        let estimated = super::token_budget::estimate(&report);
        if estimated > budget {
            return Err(format!(
                "token_budget {budget} is below the target symbol itself (~{estimated} tokens \
                 with every related item dropped); raise the budget or use read_source"
            ));
        }
        repage_relationships(&mut report);
    }
    Ok(report)
}

/// Restores honest pagination counters after a budget trim of the
/// relationships array.
fn repage_relationships(report: &mut Value) {
    let Some(returned) = report
        .pointer("/inspection/relationships/neighbors")
        .and_then(Value::as_array)
        .map(Vec::len)
    else {
        return;
    };
    let Some(page) = report
        .pointer_mut("/inspection/relationships/page")
        .and_then(Value::as_object_mut)
    else {
        return;
    };
    let total = page.get("total").and_then(Value::as_u64).unwrap_or(0);
    let offset = page.get("offset").and_then(Value::as_u64).unwrap_or(0);
    let end = offset.saturating_add(returned as u64);
    page.insert("returned".to_owned(), json!(returned));
    page.insert("has_more".to_owned(), json!(end < total));
    page.insert(
        "next_cursor".to_owned(),
        if end < total {
            json!(format!("v1:{end}"))
        } else {
            Value::Null
        },
    );
}
