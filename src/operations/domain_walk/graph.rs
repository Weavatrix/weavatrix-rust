use super::join::{Join, joined};
use crate::engine::RepositoryState;
use blazingly_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use weavatrix_graph::EdgeKind;

const DEFAULT_MAX_VISITED: usize = 2_000;
const HARD_MAX_VISITED: usize = 10_000;
const DEFAULT_MAX_EDGES: usize = 4_000;

pub(super) struct Adjacency {
    outgoing: BTreeMap<String, Vec<Hop>>,
    incoming: BTreeMap<String, Vec<Hop>>,
    children: BTreeMap<String, Vec<String>>,
    parent: BTreeMap<String, String>,
    kinds: BTreeMap<String, String>,
    port_kind: String,
    owner_kinds: BTreeSet<String>,
}

#[derive(Clone)]
pub(super) struct Hop {
    pub from: String,
    pub to: String,
    pub relation: String,
    pub detail: String,
}

impl Hop {
    fn key(&self) -> (String, String, String, String) {
        (
            self.from.clone(),
            self.to.clone(),
            self.relation.clone(),
            self.detail.clone(),
        )
    }
}

impl Adjacency {
    pub(super) fn build(
        state: &RepositoryState,
        port_kind: &str,
        owner_kinds: &[&str],
        join: Option<Join<'_>>,
    ) -> Self {
        let kinds = state
            .graph()
            .nodes()
            .iter()
            .map(|node| (node.id.as_str().to_owned(), node.kind.as_str().to_owned()))
            .collect::<BTreeMap<_, _>>();
        let owners = owner_kinds
            .iter()
            .map(|kind| (*kind).to_owned())
            .collect::<BTreeSet<_>>();
        let landings = join.map(|join| super::join::landings(state, join, &owners));
        let mut outgoing = BTreeMap::<String, Vec<Hop>>::new();
        let mut incoming = BTreeMap::<String, Vec<Hop>>::new();
        let mut children = BTreeMap::<String, Vec<String>>::new();
        let mut parent = BTreeMap::<String, String>::new();
        for edge in state.graph().edges() {
            if edge.kind == EdgeKind::Contains {
                let source = edge.source.as_str().to_owned();
                let target = edge.target.as_str().to_owned();
                children
                    .entry(source.clone())
                    .or_default()
                    .push(target.clone());
                let source_is_owner = kinds.get(&source).is_some_and(|kind| owners.contains(kind));
                if source_is_owner || !parent.contains_key(&target) {
                    parent.insert(target, source);
                }
                continue;
            }
            let hop = Hop {
                from: edge.source.as_str().to_owned(),
                to: edge.target.as_str().to_owned(),
                relation: edge.kind.as_str().to_owned(),
                detail: edge.provenance.detail.clone().unwrap_or_default(),
            };
            for hop in joined(hop, edge.kind == EdgeKind::Configures, landings.as_ref()) {
                outgoing
                    .entry(hop.from.clone())
                    .or_default()
                    .push(hop.clone());
                incoming.entry(hop.to.clone()).or_default().push(hop);
            }
        }
        Self {
            outgoing,
            incoming,
            children,
            parent,
            kinds,
            port_kind: port_kind.to_owned(),
            owner_kinds: owners,
        }
    }

    fn hops(&self, id: &str, incoming: bool) -> &[Hop] {
        if incoming {
            self.incoming.get(id).map_or(&[], Vec::as_slice)
        } else {
            self.outgoing.get(id).map_or(&[], Vec::as_slice)
        }
    }

    fn expand(&self, id: &str) -> Vec<String> {
        let mut ids = vec![id.to_owned()];
        if self.is_owner(id)
            && let Some(children) = self.children.get(id)
        {
            for child in children {
                if self.is_port(child) {
                    ids.push(child.clone());
                }
            }
        }
        if self.is_port(id)
            && let Some(owner) = self.parent.get(id)
            && self.is_owner(owner)
        {
            ids.push(owner.clone());
            if let Some(siblings) = self.children.get(owner) {
                for sibling in siblings {
                    if self.is_port(sibling) {
                        ids.push(sibling.clone());
                    }
                }
            }
        }
        ids.sort();
        ids.dedup();
        ids
    }

    fn is_port(&self, id: &str) -> bool {
        self.kinds
            .get(id)
            .is_some_and(|kind| kind == &self.port_kind)
    }

    fn is_owner(&self, id: &str) -> bool {
        self.kinds
            .get(id)
            .is_some_and(|kind| self.owner_kinds.contains(kind))
    }

    fn projected(&self, id: &str) -> String {
        let mut current = id;
        while self.is_port(current) {
            let Some(parent) = self.parent.get(current) else {
                break;
            };
            if parent == current {
                break;
            }
            if self.is_owner(parent) {
                return parent.clone();
            }
            current = parent;
        }
        id.to_owned()
    }
}

/// The walk reached the depth limit at `id`: is anything left unexplored?
fn more_beyond(
    index: &Adjacency,
    id: &str,
    relation: &str,
    incoming: bool,
    expanded: &BTreeSet<String>,
    witnessed: &BTreeSet<(String, String, String, String)>,
) -> bool {
    index.expand(id).iter().any(|next| {
        !expanded.contains(next)
            && index
                .hops(next, incoming)
                .iter()
                .any(|hop| hop.relation == relation && !witnessed.contains(&hop.key()))
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn walk_relation(
    index: &Adjacency,
    start: &str,
    depth: usize,
    relation: &str,
    incoming: bool,
    page_cap: usize,
    steps: &mut Vec<Value>,
    reasons: &mut BTreeSet<&'static str>,
) {
    let mut expanded = BTreeSet::<String>::new();
    // Parallel arrows differ only in detail (`request` and `cancel`), so the
    // detail is part of the key.
    let mut witnessed = BTreeSet::<(String, String, String, String)>::new();
    let mut queue = VecDeque::new();
    for seed in index.expand(start) {
        queue.push_back((seed, 0_usize));
    }
    let max_visited = DEFAULT_MAX_VISITED.min(HARD_MAX_VISITED);
    let max_edges = DEFAULT_MAX_EDGES.max(page_cap.saturating_mul(8));
    while let Some((id, hop)) = queue.pop_front() {
        if hop >= depth {
            reasons.insert("depth");
            continue;
        }
        if expanded.len() >= max_visited {
            reasons.insert("max_visited");
            break;
        }
        if !expanded.insert(id.clone()) {
            continue;
        }
        for hop_edge in index.hops(&id, incoming) {
            if hop_edge.relation != relation {
                continue;
            }
            let next = if incoming {
                hop_edge.from.as_str()
            } else {
                hop_edge.to.as_str()
            };
            if witnessed.insert(hop_edge.key()) {
                if steps.len() >= max_edges {
                    reasons.insert("max_edges");
                    return;
                }
                steps.push(json!({
                    "from": hop_edge.from,
                    "to": hop_edge.to,
                    "relation": hop_edge.relation,
                    "detail": hop_edge.detail,
                    "hop": hop + 1
                }));
            }
            if hop + 1 >= depth {
                if more_beyond(index, next, relation, incoming, &expanded, &witnessed) {
                    reasons.insert("depth");
                }
                continue;
            }
            for next in index.expand(next) {
                if !expanded.contains(&next) {
                    queue.push_back((next, hop + 1));
                }
            }
        }
    }
}

pub(super) fn relation_has_cycle(index: &Adjacency, steps: &[Value], relation: &str) -> bool {
    let mut outgoing = BTreeMap::<String, Vec<String>>::new();
    for step in steps {
        if step["relation"].as_str() != Some(relation) {
            continue;
        }
        let Some(from) = step["from"].as_str() else {
            continue;
        };
        let Some(to) = step["to"].as_str() else {
            continue;
        };
        outgoing
            .entry(index.projected(from))
            .or_default()
            .push(index.projected(to));
    }
    let mut color = BTreeMap::<String, u8>::new();
    outgoing
        .keys()
        .any(|node| color.get(node).copied().unwrap_or(0) == 0 && dfs(node, &outgoing, &mut color))
}

fn dfs(
    node: &str,
    outgoing: &BTreeMap<String, Vec<String>>,
    color: &mut BTreeMap<String, u8>,
) -> bool {
    color.insert(node.to_owned(), 1);
    for next in outgoing.get(node).into_iter().flatten() {
        match color.get(next).copied().unwrap_or(0) {
            1 => return true,
            0 if dfs(next, outgoing, color) => return true,
            _ => {}
        }
    }
    color.insert(node.to_owned(), 2);
    false
}
