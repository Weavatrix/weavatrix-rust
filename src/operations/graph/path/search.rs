use super::super::walk;
use crate::engine::RepositoryState;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use weavatrix_graph::{Direction, EdgeIndex, NodeIndex};

type Seen = BTreeMap<NodeIndex, Option<(NodeIndex, EdgeIndex)>>;

pub(super) struct Search {
    pub nodes: Vec<NodeIndex>,
    /// A node at `max_hops` still had an edge to a node the search never saw.
    pub bounded_hops: bool,
    /// The edge budget ran out while an edge was still unexamined.
    pub bounded_work: bool,
    /// Edges looked at, kept or not.
    pub examined: usize,
}

/// Breadth-first search, so the first path found has the fewest hops.
/// `limits` is `(max_hops, max_edges)`.
pub(super) fn bounded_path(
    state: &RepositoryState,
    source: NodeIndex,
    target: NodeIndex,
    direction: Direction,
    limits: (usize, usize),
    relations: Option<&BTreeSet<String>>,
) -> Search {
    let (max_hops, max_edges) = limits;
    let mut seen = Seen::new();
    let mut queue = VecDeque::new();
    let mut bounded_hops = false;
    let mut work = 0_usize;
    seen.insert(source, None);
    queue.push_back((source, 0_usize));
    while let Some((node, depth)) = queue.pop_front() {
        if node == target {
            return Search {
                nodes: rebuild(source, target, &seen),
                bounded_hops: false,
                bounded_work: false,
                examined: work,
            };
        }
        if depth >= max_hops {
            bounded_hops |= has_unseen_neighbor(state, node, direction, relations, &seen);
            continue;
        }
        let mut frontier = Frontier {
            seen: &mut seen,
            queue: &mut queue,
            work: &mut work,
        };
        if !frontier.expand(state, node, depth, direction, relations, max_edges) {
            return Search {
                nodes: Vec::new(),
                bounded_hops,
                bounded_work: true,
                examined: work,
            };
        }
    }
    Search {
        nodes: Vec::new(),
        bounded_hops,
        bounded_work: false,
        examined: work,
    }
}

struct Frontier<'a> {
    seen: &'a mut Seen,
    queue: &'a mut VecDeque<(NodeIndex, usize)>,
    work: &'a mut usize,
}

impl Frontier<'_> {
    /// Looks at each edge of `node` once and queues the nodes it reaches.
    /// False when the edge budget ran out with an edge still unexamined.
    fn expand(
        &mut self,
        state: &RepositoryState,
        node: NodeIndex,
        depth: usize,
        direction: Direction,
        relations: Option<&BTreeSet<String>>,
        max_edges: usize,
    ) -> bool {
        for edge in walk::adjacent(state, node, direction) {
            if *self.work >= max_edges {
                return false;
            }
            *self.work += 1;
            if !walk::keep(state, edge, relations) {
                continue;
            }
            let Some(next) = walk::neighbor(state, node, edge) else {
                continue;
            };
            if self.seen.contains_key(&next) {
                continue;
            }
            self.seen.insert(next, Some((node, edge)));
            self.queue.push_back((next, depth + 1));
        }
        true
    }
}

/// Whether the hop cap kept the search from an edge it would have followed.
fn has_unseen_neighbor(
    state: &RepositoryState,
    node: NodeIndex,
    direction: Direction,
    relations: Option<&BTreeSet<String>>,
    seen: &Seen,
) -> bool {
    walk::adjacent(state, node, direction)
        .filter(|edge| walk::keep(state, *edge, relations))
        .filter_map(|edge| walk::neighbor(state, node, edge))
        .any(|next| !seen.contains_key(&next))
}

fn rebuild(source: NodeIndex, target: NodeIndex, seen: &Seen) -> Vec<NodeIndex> {
    let mut path = vec![target];
    let mut current = target;
    while current != source {
        let Some(Some((prev, _))) = seen.get(&current).copied() else {
            return Vec::new();
        };
        path.push(prev);
        current = prev;
    }
    path.reverse();
    path
}
