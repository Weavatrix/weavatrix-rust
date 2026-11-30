use super::relation_filter;
use crate::engine::{LabelMatch, RepositoryState};
use crate::operations::occurrence::SeedLimits;
use crate::operations::{ambiguous_label, arg_str, arg_u64, optional_bool, optional_str};
use blazingly_json::{Value, json};
use std::collections::BTreeSet;
use weavatrix_graph::{Direction, NodeIndex};

mod search;
mod witness;

type Relations = Option<BTreeSet<String>>;

/// Edges one search may examine unless the caller sets `max_edges`. A search
/// is linear in the graph, so this covers every edge of a repository with
/// several hundred thousand of them (an undirected walk sees each edge from
/// both ends) while still bounding a walk over a far larger graph.
pub(crate) const DEFAULT_MAX_EDGES: usize = 1_000_000;

/// Hops one search may follow unless the caller sets `max_hops`.
pub(crate) const DEFAULT_MAX_HOPS: usize = 8;

pub fn path(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    let source = match endpoint(state, "source", arg_str(args, "source")?)? {
        End::Node(index) => index,
        End::Ambiguous(value) => return Ok(value),
    };
    let target = match endpoint(state, "target", arg_str(args, "target")?)? {
        End::Node(index) => index,
        End::Ambiguous(value) => return Ok(value),
    };
    let max_hops = bound(args, "max_hops", DEFAULT_MAX_HOPS);
    let max_edges = bound(args, "max_edges", DEFAULT_MAX_EDGES);
    if max_edges == 0 {
        return Err("max_edges must be at least 1".to_owned());
    }
    let relations = path_relations(state, args)?;
    let direction = path_direction(args)?;
    let search = search::bounded_path(
        state,
        source,
        target,
        direction,
        (max_hops, max_edges),
        relations.as_ref(),
    );
    let hops = witness::hop_witnesses(state, &search.nodes, direction, relations.as_ref());
    let (path_kind, execution) = witness::classify(&hops);
    let found = !search.nodes.is_empty();
    let incomplete = search.bounded_hops || search.bounded_work;
    let cuts = super::bounds::path_cuts(search.bounded_hops, search.bounded_work);
    let mut report = json!({
        "found": found,
        "bounded_out": incomplete,
        "max_hops": max_hops,
        "max_edges": max_edges,
        "edges_examined": search.examined,
        "hops": search.nodes.len().saturating_sub(1),
        "nodes": search.nodes.iter().filter_map(|index| state.graph().node_at(*index)).collect::<Vec<_>>(),
        "witnesses": hops,
        "path_kind": path_kind,
        "is_execution_chain": execution,
        "execution_status": "OK",
        "evidence_completeness": if incomplete { "INCOMPLETE" } else { "COMPLETE" },
        "stop_reason": super::bounds::path_stop_reason(found, search.bounded_hops, search.bounded_work)
    });
    if !found && let Some(object) = report.as_object_mut() {
        let detail = super::bounds::path_detail(&super::bounds::PathStop {
            hops: search.bounded_hops,
            work: search.bounded_work,
            max_hops,
            max_edges,
            examined: search.examined,
        });
        object.insert("stop_detail".to_owned(), json!(detail));
    }
    // Missing call edges at either end can hide a path or a shorter one.
    let calls = relations.is_none_or(|kinds| kinds.contains("calls"));
    let limits = SeedLimits::of(state, &[source, target], calls);
    limits.annotate(&mut report, "evidence_completeness", &cuts);
    Ok(report)
}

/// A caller's bound, or its default when the argument is absent.
fn bound(args: &Value, name: &str, default: usize) -> usize {
    arg_u64(args, name).map_or(default, |value| {
        usize::try_from(value).unwrap_or(usize::MAX)
    })
}

#[rustfmt::skip]
enum End { Node(NodeIndex), Ambiguous(Value) }

fn endpoint(state: &RepositoryState, role: &str, label: &str) -> Result<End, String> {
    match state.match_label(label)? {
        LabelMatch::One(index) => Ok(End::Node(index)),
        LabelMatch::None => Err(format!("node not found: {label}")),
        LabelMatch::Many(indexes) => {
            let mut value = ambiguous_label(state, label, &indexes);
            if let Some(object) = value.as_object_mut() {
                object.insert("role".to_owned(), json!(role));
                object.insert("found".to_owned(), json!(false));
            }
            Ok(End::Ambiguous(value))
        }
    }
}

fn path_relations(state: &RepositoryState, args: &Value) -> Result<Relations, String> {
    let explicit = relation_filter(state, args)?;
    let Some(kind) = optional_str(args, "path_kind")? else {
        return Ok(explicit);
    };
    let preset = kind_relations(kind)?;
    Ok(Some(match explicit {
        Some(filter) => filter.intersection(&preset).cloned().collect(),
        None => preset,
    }))
}

fn kind_relations(kind: &str) -> Result<BTreeSet<String>, String> {
    let names = match kind {
        "calls" => &["calls", "calls_workflow"][..],
        "dependency" => &[
            "imports",
            "inherits",
            "implements",
            "re_exports",
            "references",
            "depends_on_output",
        ],
        "documentation" => &["configures"],
        _ => {
            return Err("path_kind must be calls, dependency, or documentation".to_owned());
        }
    };
    Ok(names.iter().map(|name| (*name).to_owned()).collect())
}

fn path_direction(args: &Value) -> Result<Direction, String> {
    if let Ok(value) = arg_str(args, "flow_direction") {
        return Ok(match value {
            "backward" => Direction::Incoming,
            "both" => Direction::Both,
            "forward" => Direction::Outgoing,
            _ => return Err("flow_direction must be forward, backward, or both".to_owned()),
        });
    }
    Ok(match optional_bool(args, "directed")? {
        Some(false) => Direction::Both,
        _ => Direction::Outgoing,
    })
}
