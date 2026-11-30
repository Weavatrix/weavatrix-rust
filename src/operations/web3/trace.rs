//! `web3_trace`: a breadth-first walk over proved bindings, calls and imports.

use super::consumer::Index;
use super::{bounded, view};
use crate::engine::RepositoryState;
use crate::operations::{arg_str, domain_walk, optional_u64, reject_unknown_arguments};
use blazingly_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use weavatrix_graph::Node;

const DEFAULT_DEPTH: u64 = 8;
const MAX_DEPTH: usize = 32;
const DEFAULT_MAX_NODES: u64 = 64;
pub(super) const MAX_NODES: u64 = 500;

type Links<'a> = HashMap<&'a str, Vec<(&'a str, &'a str)>>;

struct Hit<'a> {
    node: &'a Node,
    hop: usize,
    relation: Option<&'a str>,
    via: Option<&'a str>,
}

pub(super) fn trace(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    reject_unknown_arguments(
        "web3_trace",
        args,
        &["label", "depth", "max_nodes", "cursor"],
    )?;
    let label = arg_str(args, "label")?;
    let depth = usize::try_from(optional_u64(args, "depth")?.unwrap_or(DEFAULT_DEPTH))
        .map_err(|_| "depth is too large")?;
    if depth == 0 || depth > MAX_DEPTH {
        return Err(format!("depth must be between 1 and {MAX_DEPTH}"));
    }
    let max = bounded(
        "max_nodes",
        optional_u64(args, "max_nodes")?.unwrap_or(DEFAULT_MAX_NODES),
        MAX_NODES,
    )?;
    let revision = &state.snapshot().revision;
    let offset = domain_walk::page_offset_for(args, revision)?;
    let index = match domain_walk::resolve_index(state, label)? {
        Ok(index) => index,
        Err(empty) => return Ok(empty),
    };
    let seed = state.node(index)?;
    let rows = Index::build(state);
    let (hits, depth_cut) = walk(&rows, seed, depth);
    let steps: Vec<Value> = hits.iter().map(step).collect();
    let call_sites: Vec<Value> = hits
        .iter()
        .filter(|hit| hit.node.kind.as_str() == "web3.consumer")
        .map(|hit| with_walk(rows.row(hit.node), hit))
        .collect();
    let total = steps.len();
    let end = offset.saturating_add(max).min(total);
    let page = steps.get(offset..end).unwrap_or_default().to_vec();
    let sites_cut = call_sites.len() > max;
    let mut reasons = Vec::new();
    if depth_cut {
        reasons.push("depth");
    }
    if end < total {
        reasons.push("page");
    }
    if sites_cut {
        reasons.push("call_sites");
    }
    Ok(json!({
        "selected": selected(&rows, seed),
        "call_sites": call_sites.iter().take(max).collect::<Vec<_>>(),
        "steps": page,
        "page": {
            "offset": offset,
            "returned": page.len(),
            "total": total,
            "has_more": end < total,
            "next_cursor": (end < total).then(|| format!("v1:{end}:{revision}"))
        },
        "coverage": view::coverage(state),
        "bounds": {
            "truncated": !reasons.is_empty(),
            "found": total,
            "shown": page.len(),
            "call_sites_found": call_sites.len(),
            "reasons": reasons,
            "depth": depth,
            "max_nodes": max,
            "revision": revision,
            "runtime": false
        }
    }))
}

fn selected(rows: &Index<'_>, seed: &Node) -> Value {
    let artifact = match seed.kind.as_str() {
        "web3.consumer" => rows.binding(seed).1,
        kind if kind == "web3.artifact" || kind.starts_with("web3.abi.") => {
            Some(view::file_of(seed))
        }
        _ => None,
    };
    json!({
        "id": seed.id,
        "label": seed.label,
        "kind": seed.kind,
        "at": view::at(seed),
        "artifact": artifact,
        "span": seed.span
    })
}

/// Real edges only: a proved binding, a call, an import, a call site's
/// enclosing function, and a contract's own members. File, repository,
/// directory and package nodes never carry a walk from one file to another.
fn links<'a>(rows: &Index<'a>) -> Links<'a> {
    let graph = rows.state().graph();
    let mut out: Links<'a> = HashMap::new();
    for edge in graph.edges() {
        let (source, target) = (edge.source.as_str(), edge.target.as_str());
        let kind = edge.kind.as_str();
        match kind {
            "web3.binds" | "calls" | "imports" => {
                out.entry(source).or_default().push((target, kind));
                out.entry(target).or_default().push((source, kind));
            }
            // A contract lists its members; a member never leads back up to
            // list its siblings.
            "contains"
                if graph
                    .node(source)
                    .is_some_and(|n| n.kind.as_str() == "web3.artifact") =>
            {
                out.entry(source).or_default().push((target, kind));
            }
            _ => {}
        }
    }
    for node in graph
        .nodes()
        .iter()
        .filter(|n| n.kind.as_str() == "web3.consumer")
    {
        if let Some(owner) = rows.enclosing(node) {
            out.entry(node.id.as_str())
                .or_default()
                .push((owner.id.as_str(), "enclosed_by"));
        }
    }
    for list in out.values_mut() {
        list.sort_by_cached_key(|(id, _)| order_key(graph.node(id), id));
        list.dedup();
    }
    out
}
fn order_key(node: Option<&Node>, id: &str) -> (String, u32, u32, String) {
    let (file, line, column) = node
        .and_then(|node| node.span.as_ref())
        .map_or((String::new(), 0, 0), |span| {
            (span.file.clone(), span.start.line, span.start.column)
        });
    (file, line, column, id.to_owned())
}

/// Breadth-first, so a node's hop is its fewest edges from the seed and the
/// steps arrive in non-decreasing distance. Reports whether `depth` stopped
/// the walk short of a node it could still have reached.
fn walk<'a>(rows: &Index<'a>, seed: &'a Node, depth: usize) -> (Vec<Hit<'a>>, bool) {
    let state = rows.state();
    let links = links(rows);
    let mut hits = vec![Hit {
        node: seed,
        hop: 0,
        relation: None,
        via: None,
    }];
    let mut reached = HashSet::from([seed.id.as_str()]);
    let mut queue = VecDeque::from([0_usize]);
    let mut depth_cut = false;
    while let Some(at) = queue.pop_front() {
        let (node, hop) = (hits[at].node, hits[at].hop);
        if hop > 0 && matches!(node.kind.as_str(), "package" | "repository") {
            continue;
        }
        for &(next, relation) in links.get(node.id.as_str()).into_iter().flatten() {
            if reached.contains(next) {
                continue;
            }
            if hop >= depth {
                depth_cut = true;
                break;
            }
            let Some(found) = state.graph().node(next) else {
                continue;
            };
            reached.insert(found.id.as_str());
            hits.push(Hit {
                node: found,
                hop: hop + 1,
                relation: Some(relation),
                via: Some(node.id.as_str()),
            });
            queue.push_back(hits.len() - 1);
        }
    }
    (hits, depth_cut)
}

fn step(hit: &Hit<'_>) -> Value {
    json!({
        "id": hit.node.id,
        "label": hit.node.label,
        "kind": hit.node.kind,
        "relation": hit.relation,
        "via": hit.via,
        "hop": hit.hop,
        "file": view::file_of(hit.node),
        "line": hit.node.span.as_ref().map(|span| span.start.line),
        "at": view::at(hit.node),
        "span": hit.node.span
    })
}

fn with_walk(mut row: Value, hit: &Hit<'_>) -> Value {
    if let Some(object) = row.as_object_mut() {
        object.insert("hop".to_owned(), json!(hit.hop));
        object.insert("relation".to_owned(), json!(hit.relation));
        object.insert("via".to_owned(), json!(hit.via));
    }
    row
}
