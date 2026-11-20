use super::super::{compact_node, neighbors};
use crate::engine::RepositoryState;
use crate::operations::{arg_bool, arg_str, optional_u64};
use blazingly_json::{Value, json};
use weavatrix_graph::NodeKind;

pub fn endpoints(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    let method = arg_str(args, "method").ok();
    let path = arg_str(args, "path").ok();
    let mut endpoints = state
        .graph()
        .nodes()
        .iter()
        .enumerate()
        .filter(|(_, node)| node.kind == NodeKind::Endpoint)
        .filter(|(_, node)| method.is_none_or(|value| node.label.starts_with(value)))
        .filter(|(_, node)| path.is_none_or(|value| node.label.ends_with(value)))
        .filter(|(slot, _)| crate::operations::node_is_visible(state, *slot, args))
        .map(|(_, node)| node)
        .collect::<Vec<_>>();
    endpoints.sort_unstable_by(|left, right| left.label.cmp(&right.label));
    if let Some(path) = path
        && arg_bool(args, "trace").unwrap_or(false)
    {
        let endpoint = endpoints
            .first()
            .ok_or_else(|| format!("endpoint not found: {path}"))?;
        return neighbors(state, &json!({"label": endpoint.id.as_str()}));
    }
    let total = endpoints.len();
    let max = optional_u64(args, "max_results")?.unwrap_or(DEFAULT_PAGE);
    if max == 0 || max > 500 {
        return Err("max_results must be between 1 and 500".to_owned());
    }
    let max = usize::try_from(max).unwrap_or(500);
    let offset = super::super::page_offset(args)?.min(total);
    let page = endpoints
        .into_iter()
        .skip(offset)
        .take(max)
        .map(compact_node)
        .collect::<Vec<_>>();
    let returned = page.len();
    let end = offset.saturating_add(returned);
    Ok(json!({
        "endpoints": page,
        "endpoints_total": total,
        "offset": offset,
        "returned": returned,
        "truncated": end < total || offset > 0,
        "has_more": end < total,
        "next_cursor": (end < total).then(|| format!("v1:{end}"))
    }))
}

/// One page of the inventory unless the caller asks for another size: a
/// large router tree has hundreds of routes.
const DEFAULT_PAGE: u64 = 100;
