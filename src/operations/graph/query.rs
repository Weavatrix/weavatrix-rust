use super::relation_filter;
use super::seeds::resolve_seeds;
use super::walk::traverse;
use crate::engine::{LabelMatch, RepositoryState};
use crate::operations::{optional_bool, optional_str, optional_u64};
use blazingly_json::{Value, json};
use std::collections::BTreeSet;
use weavatrix_graph::{Direction, Node, NodeIndex, NodeKind};

/// Default node cap beyond the seeds: an exact seed walk, and a ranked
/// question, which already starts from up to twelve seeds.
const SEEDED_NODES: u64 = 80;
const QUESTION_NODES: u64 = 30;

pub fn query(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    let resolved = resolve_seeds(state, args)?;
    let depth = usize::try_from(optional_u64(args, "depth")?.unwrap_or(3)).unwrap_or(usize::MAX);
    let default_nodes = if resolved.tokens.is_empty() {
        SEEDED_NODES
    } else {
        QUESTION_NODES
    };
    // Seeds are what the caller named or the question resolved; they never
    // spend the cap on the nodes the walk reaches from them.
    let max_nodes = usize::try_from(optional_u64(args, "max_nodes")?.unwrap_or(default_nodes))
        .unwrap_or(usize::MAX)
        .saturating_add(resolved.seeds.len());
    let include_frontier = optional_bool(args, "include_frontier")?.unwrap_or(false);
    // An explicit intent outranks the one a question implies; an explicit
    // flow_direction outranks both.
    let intent = match optional_str(args, "intent")? {
        Some(intent) => Some((intent, intent_direction(intent)?)),
        None => resolved.intent.zip(resolved.direction),
    };
    let direction = match optional_str(args, "flow_direction")? {
        Some("forward") => Direction::Outgoing,
        Some("backward") => Direction::Incoming,
        Some("both") => Direction::Both,
        Some(other) => {
            return Err(format!(
                "flow_direction must be forward, backward, or both, not {other:?}"
            ));
        }
        None => intent.map_or(Direction::Both, |(_, direction)| direction),
    };
    let traversal = optional_str(args, "mode")?;
    let dfs = match traversal {
        None | Some("bfs") => false,
        Some("dfs") => true,
        Some(other) => return Err(format!("mode must be bfs or dfs, not {other:?}")),
    };
    let relations = relation_filter(state, args)?;
    let walk = traverse(
        state,
        resolved.seeds.clone(),
        depth,
        max_nodes,
        direction,
        dfs,
        relations.as_ref(),
    );
    let nodes = walk
        .nodes
        .iter()
        .filter_map(|(index, distance)| {
            let node = state.graph().node_at(*index)?;
            crate::operations::node_is_visible(state, index.index(), args)
                .then(|| json!({"node": super::compact_node(node), "distance": distance}))
        })
        .collect::<Vec<_>>();
    let edges = walk
        .edges
        .iter()
        .filter_map(|index| state.graph().edge_at(*index).map(super::compact_edge))
        .collect::<Vec<_>>();
    let budget = crate::operations::token_budget::requested(args)?;
    let mut bounds = walk.report(state.graph(), include_frontier);
    let mut report = json!({
        "nodes": nodes,
        "edges": edges,
        "truncated": !walk.evidence_complete(),
        "resolved_seeds": seed_summaries(state, &resolved.seeds),
        "alternatives": seed_summaries(state, &resolved.alternatives),
        "intent": intent.map(|(name, _)| name),
        "tokens": resolved.tokens
    });
    if let (Some(object), Some(extra)) = (report.as_object_mut(), bounds.as_object_mut()) {
        object.append(extra);
        // `mode` on the answer is the witness kind; the walk order is echoed
        // apart from it when the caller chose one.
        if let Some(traversal) = traversal {
            object.insert("traversal".to_owned(), json!(traversal));
        }
    }
    // Bookkeeping and echo go before evidence: the frontier, then the
    // unchosen seed candidates, then edges, and nodes last.
    crate::operations::token_budget::fit(
        &mut report,
        budget,
        &["/frontier", "/alternatives", "/edges", "/nodes"],
    );
    let dropped = report["token_budget"]["dropped_items"]
        .as_u64()
        .unwrap_or(0);
    if dropped > 0
        && let Some(value) = report.pointer_mut("/truncated")
    {
        *value = json!(true);
    }
    Ok(report)
}

/// The walk direction an explicit `intent` selects.
fn intent_direction(intent: &str) -> Result<Direction, String> {
    match intent {
        "callers" => Ok(Direction::Incoming),
        "callees" | "imports" => Ok(Direction::Outgoing),
        other => Err(format!(
            "intent must be callers, callees, or imports for query_graph, not {other:?}"
        )),
    }
}

pub fn dependents(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    crate::operations::require_graph_precision(args)?;
    let seeds = dependent_seeds(state, args)?;
    let depth = usize::try_from(optional_u64(args, "depth")?.unwrap_or(3)).unwrap_or(usize::MAX);
    let max = usize::try_from(optional_u64(args, "max_nodes")?.unwrap_or(40)).unwrap_or(usize::MAX);
    let include_frontier = optional_bool(args, "include_frontier")?.unwrap_or(false);
    let include_seeds = optional_bool(args, "include_seeds")?.unwrap_or(false);
    // Every declaration of a path seed is a seed; none of them spends max_nodes.
    let walk = traverse(
        state,
        seeds.clone(),
        depth,
        max.saturating_add(seeds.len()),
        Direction::Incoming,
        false,
        Some(&super::coupling::coupling_relations()),
    );
    let seed_slots = seeds
        .iter()
        .map(|index| index.index())
        .collect::<BTreeSet<_>>();
    let nodes = walk
        .nodes
        .iter()
        .filter(|(index, _)| !seed_slots.contains(&index.index()))
        .filter_map(|(index, distance)| {
            let node = state.graph().node_at(*index)?;
            Some(json!({"node": super::compact_node(node), "distance": distance}))
        })
        .take(max)
        .collect::<Vec<_>>();
    let primary = primary_seed(state, &seeds);
    let mut report = json!({
        "seed": super::compact_node(state.node(primary)?),
        "dependents": nodes,
        "relations": super::coupling::coupling_relations().iter().collect::<Vec<_>>(),
        "precision": "graph",
        "semantic_precision": "BOUNDED_STATIC",
        "truncated": !walk.evidence_complete(),
        "seed_count": seeds.len()
    });
    if seeds.len() > 1
        && include_seeds
        && let Some(object) = report.as_object_mut()
    {
        let listed = seeds
            .iter()
            .filter_map(|index| state.node(*index).ok().map(super::compact_node))
            .collect::<Vec<_>>();
        object.insert("seeds".to_owned(), json!(listed));
    }
    let mut bounds = walk.report(state.graph(), include_frontier);
    if let (Some(object), Some(extra)) = (report.as_object_mut(), bounds.as_object_mut()) {
        object.append(extra);
    }
    Ok(report)
}

fn dependent_seeds(state: &RepositoryState, args: &Value) -> Result<Vec<NodeIndex>, String> {
    let label = optional_str(args, "label")?
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let path = optional_str(args, "path")?
        .map(str::trim)
        .filter(|value| !value.is_empty());
    match (label, path) {
        (None, None) => Err("get_dependents requires label or path".to_owned()),
        (None, Some(path)) => file_seeds(state, path),
        (Some(label), path) => seeds_for_label(state, label, path),
    }
}

fn seeds_for_label(
    state: &RepositoryState,
    label: &str,
    path: Option<&str>,
) -> Result<Vec<NodeIndex>, String> {
    let picked = match state.match_label(label)? {
        LabelMatch::One(index) => vec![index],
        LabelMatch::None => return Err(format!("node not found: {label}")),
        LabelMatch::Many(indexes) => {
            let Some(path) = path else {
                return Err(state.resolve_node(label).unwrap_err());
            };
            indexes
                .into_iter()
                .filter(|index| {
                    state
                        .node(*index)
                        .is_ok_and(|node| node_in_file(node, path))
                })
                .collect()
        }
    };
    if let Some(path) = path {
        let in_file = picked
            .into_iter()
            .filter(|index| {
                state
                    .node(*index)
                    .is_ok_and(|node| node_in_file(node, path))
            })
            .collect::<Vec<_>>();
        return match in_file.len() {
            0 => Err(format!("node {label} is not in {path}")),
            1 => Ok(in_file),
            _ => Err(format!(
                "ambiguous node label {label:?} in {path}; pass a candidate id"
            )),
        };
    }
    match picked.len() {
        1 => Ok(picked),
        0 => Err(format!("node not found: {label}")),
        _ => Err(state.resolve_node(label).unwrap_err()),
    }
}

fn file_seeds(state: &RepositoryState, path: &str) -> Result<Vec<NodeIndex>, String> {
    let mut seeds = Vec::new();
    for (slot, node) in state.graph().nodes().iter().enumerate() {
        if !node_in_file(node, path) {
            continue;
        }
        seeds.push(NodeIndex::new(
            u32::try_from(slot).map_err(|_| "node index overflow")?,
        ));
    }
    if seeds.is_empty() {
        return Err(format!("no graph nodes for file {path}"));
    }
    Ok(seeds)
}

fn primary_seed(state: &RepositoryState, seeds: &[NodeIndex]) -> NodeIndex {
    seeds
        .iter()
        .copied()
        .find(|index| {
            state
                .node(*index)
                .is_ok_and(|node| node.kind == NodeKind::File)
        })
        .unwrap_or(seeds[0])
}

fn node_in_file(node: &Node, path: &str) -> bool {
    let wanted = file_key(path);
    if node.kind == NodeKind::File && file_key(&node.label) == wanted {
        return true;
    }
    node.span
        .as_ref()
        .is_some_and(|span| file_key(&span.file) == wanted)
}

fn file_key(path: &str) -> String {
    path.replace('\\', "/")
        .trim_start_matches("./")
        .trim_end_matches('/')
        .to_ascii_lowercase()
}

/// Seed rows name the node; its span is on the node row of the walk.
fn seed_summaries(state: &RepositoryState, seeds: &[NodeIndex]) -> Vec<Value> {
    seeds
        .iter()
        .filter_map(|index| {
            let node = state.graph().node_at(*index)?;
            Some(json!({
                "id": node.id,
                "label": node.label,
                "kind": node.kind
            }))
        })
        .collect()
}
