use super::super::walk;
use crate::engine::RepositoryState;
use blazingly_json::{Value, json};
use std::collections::BTreeSet;
use weavatrix_graph::{Direction, NodeIndex};

pub(super) fn hop_witnesses(
    state: &RepositoryState,
    nodes: &[NodeIndex],
    direction: Direction,
    relations: Option<&BTreeSet<String>>,
) -> Vec<Value> {
    nodes
        .windows(2)
        .filter_map(|pair| hop_json(state, pair[0], pair[1], direction, relations))
        .collect()
}

fn hop_json(
    state: &RepositoryState,
    from: NodeIndex,
    to: NodeIndex,
    direction: Direction,
    relations: Option<&BTreeSet<String>>,
) -> Option<Value> {
    let origin = state.graph().node_at(from)?;
    let dest = state.graph().node_at(to)?;
    let directed = walk::adjacent(state, from, direction).collect::<BTreeSet<_>>();
    let mut relations_json = Vec::new();
    let mut traversed = None;
    for edge in walk::adjacent(state, from, Direction::Both) {
        if walk::neighbor(state, from, edge) != Some(to) {
            continue;
        }
        let data = state.graph().edge_at(edge)?;
        let item = json!({
            "relation": data.kind,
            "provenance": data.provenance
        });
        if traversed.is_none() && directed.contains(&edge) && walk::keep(state, edge, relations) {
            traversed = Some(item.clone());
        }
        relations_json.push(item);
    }
    let first = traversed.or_else(|| relations_json.first().cloned())?;
    Some(json!({
        "from": origin.id,
        "to": dest.id,
        "relation": first["relation"],
        "provenance": first["provenance"],
        "relations": relations_json
    }))
}

pub(super) fn classify(hops: &[Value]) -> (&'static str, bool) {
    let mut calls = false;
    let mut dependency = false;
    let mut documentation = false;
    for hop in hops {
        for item in hop["relations"].as_array().into_iter().flatten() {
            match item["relation"].as_str().unwrap_or("") {
                "calls" | "calls_workflow" => calls = true,
                "configures" => documentation = true,
                _ => dependency = true,
            }
        }
    }
    match (calls, dependency, documentation) {
        (false, false, false) => ("none", false),
        (true, false, false) => ("calls", true),
        (false, true, false) => ("dependency", false),
        (false, false, true) => ("documentation", false),
        _ => ("mixed", false),
    }
}
