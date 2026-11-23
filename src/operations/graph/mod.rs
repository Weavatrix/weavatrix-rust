use crate::engine::RepositoryState;
use crate::operations::{arg_str, optional_bool, optional_u64};
use blazingly_json::{Value, json};

mod bounds;
mod coupling;
mod lane;
mod pagination;
mod path;
mod query;
mod related;
mod seeds;
mod trace;
pub(super) mod views;
mod walk;

pub(crate) use coupling::coupling_relations;
pub(super) use lane::{open_repository, rebuild};
pub(crate) use pagination::page_offset;
pub use path::path;
pub use query::{dependents, query};
pub(crate) use related::pick_related;
pub(super) use trace::endpoint as trace_endpoint;
pub use views::{communities, endpoints, hubs, module_map};
pub(super) use walk::traverse;

pub(super) fn counts(state: &RepositoryState) -> Value {
    json!({
        "nodes": state.graph().node_count(),
        "edges": state.graph().edge_count(),
        "build_ms": state.build_time().as_secs_f64() * 1000.0
    })
}

pub(crate) fn compact_node(node: &weavatrix_graph::Node) -> Value {
    let mut value = json!({
        "id": node.id,
        "label": node.label,
        "kind": node.kind
    });
    if let Some(object) = value.as_object_mut() {
        if let Some(language) = &node.language {
            object.insert("language".to_owned(), json!(language));
        }
        if let Some(span) = &node.span {
            object.insert("span".to_owned(), json!(span));
        }
    }
    value
}

fn compact_neighbor(
    direction: &str,
    edge: &weavatrix_graph::Edge,
    other: Option<&weavatrix_graph::Node>,
) -> Value {
    let mut row = json!({
        "direction": direction,
        "relation": edge.kind,
        "node": other.map(compact_node)
    });
    if let Some(object) = row.as_object_mut() {
        if let Some(weavatrix_graph::AttributeValue::String(coupling)) =
            edge.attributes.get("coupling")
        {
            object.insert("coupling".to_owned(), json!(coupling));
        }
        if let Some(line) = edge.provenance.span.as_ref().map(|span| span.start.line) {
            object.insert("line".to_owned(), json!(line));
        }
    }
    row
}

pub(crate) fn compact_edge(edge: &weavatrix_graph::Edge) -> Value {
    let mut value = json!({
        "source": edge.source,
        "target": edge.target,
        "kind": edge.kind
    });
    if let Some(object) = value.as_object_mut() {
        if let Some(weavatrix_graph::AttributeValue::String(coupling)) =
            edge.attributes.get("coupling")
        {
            object.insert("coupling".to_owned(), json!(coupling));
        }
        if let Some(line) = edge.provenance.span.as_ref().map(|span| span.start.line) {
            object.insert("line".to_owned(), json!(line));
        }
    }
    value
}

pub fn stats(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    let census = state.census();
    let fresh = if state.evidence().receipt().complete {
        "CURRENT"
    } else {
        "INCOMPLETE"
    };
    // Static per build, not per repository or per call: opt in rather than pay for it every time.
    // evidence counts edges. CURRENT means this loaded snapshot, not a new walk of the disk.
    // The root is on repository_context, which leaves out the scan revision printed here.
    let mut report = json!({
        "revision": state.snapshot().revision,
        "nodes": state.graph().node_count(),
        "edges": state.graph().edge_count(),
        "build_ms": state.build_time().as_secs_f64() * 1000.0,
        "node_kinds": census.kinds,
        // Tests, fixtures and data files: product kinds are node_kinds minus these.
        "non_product_node_kinds": views::non_product_node_kinds(state),
        "relations": census.relations,
        "evidence": census.evidence,
        "evidence_unit": "edges",
        "evidence_share": evidence_share(&census.evidence),
        "freshness": {
            "state": fresh,
            "basis": "loaded_snapshot",
            "incremental_hashes_reused": state.scan_report().cache.reused_hashes,
            "content_reads": state.scan_report().cache.content_reads
        },
        "scan_exclusions": views::scan_exclusions(state)
    });
    if optional_bool(args, "include_capabilities")?.unwrap_or(false)
        && let Some(object) = report.as_object_mut()
    {
        object.insert(
            "capabilities".to_owned(),
            json!(state.snapshot().capabilities),
        );
    }
    Ok(report)
}

pub fn get_node(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    let index = state.resolve_node(arg_str(args, "label")?)?;
    let node = state.node(index)?;
    Ok(json!({
        "node": node,
        "incoming": state.graph().in_degree(index),
        "outgoing": state.graph().out_degree(index)
    }))
}

pub fn neighbors(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    let index = state.resolve_node(arg_str(args, "label")?)?;
    let filter = relation_filter(state, args)?;
    let offset = page_offset(args)?;
    let max_results =
        usize::try_from(optional_u64(args, "max_results")?.unwrap_or(50)).unwrap_or(usize::MAX);
    if max_results == 0 || max_results > 500 {
        return Err("max_results must be between 1 and 500".to_owned());
    }
    let full = full_detail(args)?;
    let mut items = Vec::with_capacity(max_results);
    let mut total = 0_usize;
    for (direction, edges) in [
        (
            "outgoing",
            state.graph().outgoing_at(index).collect::<Vec<_>>(),
        ),
        (
            "incoming",
            state.graph().incoming_at(index).collect::<Vec<_>>(),
        ),
    ] {
        for edge in edges {
            if filter
                .as_ref()
                .is_some_and(|kinds| !kinds.contains(edge.kind.as_str()))
            {
                continue;
            }
            let other = if direction == "outgoing" {
                state.graph().node(edge.target.as_str())
            } else {
                state.graph().node(edge.source.as_str())
            };
            if let Some(node) = other
                && let Some(slot) = state.graph().node_index(node.id.as_str())
                && !crate::operations::node_is_visible(state, slot.index(), args)
            {
                continue;
            }
            if total >= offset && items.len() < max_results {
                items.push(if full {
                    json!({"direction": direction, "edge": edge, "node": other})
                } else {
                    compact_neighbor(direction, edge, other)
                });
            }
            total = total.saturating_add(1);
        }
    }
    let returned = items.len();
    let end = offset.saturating_add(returned);
    let seed = state.node(index)?;
    Ok(json!({
        "node": if full { json!(seed) } else { compact_node(seed) },
        "neighbors": items,
        "page": {
            "offset": offset,
            "returned": returned,
            "total": total,
            "has_more": end < total,
            "next_cursor": (end < total).then(|| format!("v1:{end}"))
        }
    }))
}

#[allow(clippy::cast_precision_loss)]
fn evidence_share(evidence: &std::collections::BTreeMap<String, u64>) -> Value {
    let total = evidence.values().copied().sum::<u64>();
    if total == 0 {
        return json!({});
    }
    let mut share = json!({});
    if let Some(object) = share.as_object_mut() {
        for (key, count) in evidence {
            let rounded = ((*count as f64) / (total as f64) * 1000.0).round() / 1000.0;
            object.insert(key.clone(), json!(rounded));
        }
    }
    share
}

/// The relations a caller kept. A name no edge of this graph carries can only
/// filter everything out, so it is an error that lists the relations present
/// rather than an empty page that reads like "no neighbors".
pub(super) fn relation_filter(
    state: &RepositoryState,
    args: &Value,
) -> Result<Option<std::collections::BTreeSet<String>>, String> {
    const EXPECTED: &str = "relation_filter must be a relation name or a non-empty array of them";
    let Some(value) = args.get("relation_filter") else {
        return Ok(None);
    };
    let kinds = if let Some(value) = value.as_str() {
        std::collections::BTreeSet::from([value.to_owned()])
    } else {
        value
            .as_array()
            .ok_or_else(|| EXPECTED.to_owned())?
            .iter()
            .map(|item| item.as_str().map(str::to_owned))
            .collect::<Option<std::collections::BTreeSet<String>>>()
            .ok_or_else(|| EXPECTED.to_owned())?
    };
    if kinds.is_empty() {
        return Err(EXPECTED.to_owned());
    }
    let present = &state.census().relations;
    if let Some(unknown) = kinds
        .iter()
        .find(|kind| !present.contains_key(kind.as_str()))
    {
        let listed = present.keys().cloned().collect::<Vec<_>>().join(", ");
        return Err(format!(
            "relation_filter names {unknown:?}, which no edge in this graph carries; relations present: {listed}"
        ));
    }
    Ok(Some(kinds))
}

/// `compact` (the default) or `full`; any other value is an error.
fn full_detail(args: &Value) -> Result<bool, String> {
    match crate::operations::optional_str(args, "response_detail")? {
        None | Some("compact") => Ok(false),
        Some("full") => Ok(true),
        Some(other) => Err(format!(
            "response_detail must be compact or full, not {other:?}"
        )),
    }
}
