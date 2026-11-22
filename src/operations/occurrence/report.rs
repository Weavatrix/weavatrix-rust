use super::position::{GraphHit, Query, Role};
use super::scip::{Loaded, ScipHit};
use crate::engine::RepositoryState;
use crate::operations::{optional_str, optional_u64};
use blazingly_json::{Value, json};
use weavatrix_graph::{Node, SourceSpan};

pub(super) fn required_query(args: &Value) -> Result<Query, String> {
    optional_query(args)?.ok_or_else(|| "path, line, and column are required".to_owned())
}

pub(super) fn optional_query(args: &Value) -> Result<Option<Query>, String> {
    let path = optional_str(args, "path")?;
    let line = optional_u64(args, "line")?;
    let column = optional_u64(args, "column")?;
    match (path, line, column) {
        (None, None, None) => Ok(None),
        (Some(path), Some(line), Some(column)) => Ok(Some(Query::new(path, line, column)?)),
        _ => Err("path, line, and column must be supplied together".to_owned()),
    }
}

pub(super) fn sources(scip: Option<&Loaded>) -> Value {
    json!({
        "graph": true,
        "scip": scip.map_or_else(
            || json!({"present": false, "consulted": false}),
            |loaded| json!({
                "present": true,
                "consulted": true,
                "path": loaded.relative
            })
        ),
        "stack_graphs": {
            "present": false,
            "consulted": false,
            "reason": "github/stack-graphs is archived; Weavatrix does not take it as a live dependency"
        }
    })
}

pub(super) fn query_json(query: &Query) -> Value {
    json!({"path": query.path, "line": query.line, "column": query.column})
}

pub(super) fn node_json(node: &Node) -> Value {
    json!({
        "id": node.id,
        "label": node.label,
        "kind": node.kind,
        "span": node.span
    })
}

/// Candidates for a label that matches more than one node. The next call can
/// pass a candidate `id`, which resolves as that exact node.
pub(crate) fn ambiguous_label(
    state: &RepositoryState,
    label: &str,
    indexes: &[weavatrix_graph::NodeIndex],
) -> Value {
    const CAP: usize = 32;
    let total = indexes.len();
    let candidates = indexes
        .iter()
        .take(CAP)
        .filter_map(|index| state.node(*index).ok().map(candidate_json))
        .collect::<Vec<_>>();
    json!({
        "state": "AMBIGUOUS",
        "label": label,
        "candidates": candidates,
        "candidates_total": total,
        "truncated": total > CAP,
        "reason": "ambiguous node label; pass a candidate id or a source position"
    })
}

fn candidate_json(node: &Node) -> Value {
    let mut value = node_json(node);
    if let (Some(object), Some(language)) = (value.as_object_mut(), node.language.as_ref()) {
        object.insert("language".to_owned(), json!(language));
    }
    value
}

pub(super) fn graph_definition(state: &RepositoryState, hit: &GraphHit) -> Result<Value, String> {
    Ok(node_json(state.node(hit.index)?))
}

pub(super) fn scip_definition(state: &RepositoryState, hit: &ScipHit) -> Value {
    let mapped = hit.definition.as_ref().and_then(|span| {
        let query = Query {
            path: super::path::normalize(span.file.as_str()),
            line: span.start.line,
            column: span.start.column,
        };
        super::position::resolve(state, &query)
            .and_then(|graph| state.node(graph.index).ok())
            .map(node_json)
    });
    json!({
        "id": mapped.as_ref().and_then(|node| node.get("id").cloned()),
        "label": mapped.as_ref().and_then(|node| node.get("label").cloned()),
        "kind": mapped.as_ref().and_then(|node| node.get("kind").cloned()),
        "span": hit.definition,
        "scip_symbol": hit.symbol
    })
}

pub(super) fn occurrence_json(hit: &GraphHit) -> Value {
    json!({
        "role": match hit.role {
            Role::Definition => "definition",
            Role::Usage => "usage",
        },
        "span": hit.span,
        "extractor": hit.extractor,
        "relation": hit.relation
    })
}

pub(super) fn page_limit(args: &Value) -> Result<(usize, usize), String> {
    let max =
        usize::try_from(optional_u64(args, "max_results")?.unwrap_or(50)).unwrap_or(usize::MAX);
    if max == 0 || max > 500 {
        return Err("max_results must be between 1 and 500".to_owned());
    }
    Ok((super::super::graph::page_offset(args)?, max))
}

pub(super) fn page_json(offset: usize, returned: usize, total: usize) -> Value {
    let end = offset.saturating_add(returned);
    json!({
        "offset": offset,
        "returned": returned,
        "total": total,
        "has_more": end < total,
        "next_cursor": (end < total).then(|| format!("v1:{end}"))
    })
}

pub(super) fn span_key(span: &SourceSpan) -> (String, u32, u32) {
    (
        super::path::normalize(span.file.as_str()),
        span.start.line,
        span.start.column,
    )
}
