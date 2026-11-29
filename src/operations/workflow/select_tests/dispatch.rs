//! Name-dispatched reachability. A dispatch hub is a function whose calls fan
//! out through a match or switch keyed by string literals; a caller of the
//! hub reaches one handler only by naming its key. The symbol walk here finds
//! the hubs above a changed file and the keys whose handler reaches it.

use super::arms::Arms;
use crate::engine::RepositoryState;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use weavatrix_graph::{EdgeKind, GraphView, Node, NodeIndex, NodeKind};

/// Fewest keyed arms holding a call that make a function a dispatch hub.
const MIN_HUB_ARMS: usize = 6;

/// A key whose handler reaches the changed file: the hub that matches it, the
/// handler it dispatches to, and the hops from the changed file to a caller
/// that names it.
pub(super) struct DispatchKey {
    pub key: String,
    pub hub: String,
    pub via: String,
    pub distance: u64,
}

/// What the symbol walk found: reaching keys, the files of their hubs, every
/// file whose declarations reach the change without crossing a hub (with the
/// fewest hops), and whether `max_symbols` cut the walk.
pub(super) struct Dispatch {
    pub keys: Vec<DispatchKey>,
    pub hub_files: BTreeSet<String>,
    pub reached_files: BTreeMap<String, u64>,
    pub cut: bool,
}

/// Declarations by the file that holds them, built once per selection.
pub(super) struct FileSymbols(BTreeMap<String, Vec<NodeIndex>>);

impl FileSymbols {
    pub(super) fn new(state: &RepositoryState) -> Self {
        let mut files = BTreeMap::<String, Vec<NodeIndex>>::new();
        for (slot, node) in state.graph().nodes().iter().enumerate() {
            let (Some(span), Ok(slot)) = (node.span.as_ref(), u32::try_from(slot)) else {
                continue;
            };
            if node.kind != NodeKind::File {
                files
                    .entry(span.file.replace('\\', "/"))
                    .or_default()
                    .push(NodeIndex::new(slot));
            }
        }
        Self(files)
    }

    pub(super) fn of(&self, file: &str) -> &[NodeIndex] {
        self.0.get(file).map_or(&[], Vec::as_slice)
    }
}

/// A function shaped like a dispatch table: its keyed arms and the calls it
/// makes, each with the 1-based line it sits on.
struct Hub {
    index: NodeIndex,
    arms: Arms,
    calls: Vec<(u32, NodeIndex)>,
}

/// Walks callers (calls and references) up from the declarations of `file`.
/// A hub that dispatches a key toward what the walk reached is not walked
/// through, since every caller above it would reach every handler. Once the
/// walk ends, each hub contributes the keys whose handler reaches the changed
/// file within `depth`. `max_symbols` bounds the walk; a walk it cut is
/// reported as `cut`.
pub(super) fn analyze(
    state: &RepositoryState,
    symbols: &FileSymbols,
    file: &str,
    depth: u64,
    max_symbols: usize,
) -> Dispatch {
    let graph = state.graph();
    let mut distance = BTreeMap::new();
    let mut queue = VecDeque::new();
    for seed in symbols.of(file) {
        distance.insert(*seed, 0_u64);
        queue.push_back(*seed);
    }
    let mut hubs = Vec::new();
    let mut cut = false;
    while let Some(node) = queue.pop_front() {
        let hops = distance[&node];
        if hops > 0
            && let Some(hub) = hub_at(state, node)
            && hub.calls.iter().any(|(line, target)| {
                hub.arms.keys_at(*line).is_some()
                    && distance.get(target).is_some_and(|near| *near < hops)
            })
        {
            hubs.push(hub);
            continue;
        }
        if hops >= depth {
            continue;
        }
        for edge in graph.incoming_edges(node) {
            let coupled = graph
                .edge_at(edge)
                .is_some_and(|edge| matches!(edge.kind, EdgeKind::Calls | EdgeKind::References));
            let Some(caller) = graph
                .edge_endpoints(edge)
                .map(weavatrix_graph::EdgeEndpoints::source)
            else {
                continue;
            };
            if !coupled || distance.contains_key(&caller) {
                continue;
            }
            if distance.len() >= max_symbols {
                cut = true;
                break;
            }
            distance.insert(caller, hops + 1);
            queue.push_back(caller);
        }
    }
    let hub_slots = hubs.iter().map(|hub| hub.index).collect::<BTreeSet<_>>();
    let mut reached_files = BTreeMap::<String, u64>::new();
    for (index, hops) in &distance {
        let Some(span) = graph.node_at(*index).and_then(|node| node.span.as_ref()) else {
            continue;
        };
        if *hops > 0 && !hub_slots.contains(index) {
            let entry = reached_files
                .entry(span.file.replace('\\', "/"))
                .or_insert(*hops);
            *entry = (*entry).min(*hops);
        }
    }
    let mut found = Dispatch {
        keys: Vec::new(),
        hub_files: BTreeSet::new(),
        reached_files,
        cut,
    };
    for hub in &hubs {
        reaching_keys(state, hub, &distance, depth, &mut found);
    }
    found.keys.sort_by(|left, right| {
        left.distance
            .cmp(&right.distance)
            .then_with(|| left.key.cmp(&right.key))
    });
    found
}

/// The function at `index` when it is a dispatch hub: at least
/// [`MIN_HUB_ARMS`] arms keyed by string literals, as many of them holding a
/// call.
fn hub_at(state: &RepositoryState, index: NodeIndex) -> Option<Hub> {
    let graph = state.graph();
    let node = graph.node_at(index)?;
    if !matches!(node.kind, NodeKind::Function | NodeKind::Method) {
        return None;
    }
    let calls = graph
        .outgoing_edges(index)
        .filter_map(|edge| Some((graph.edge_at(edge)?, graph.edge_endpoints(edge)?.target())))
        .filter(|(edge, _)| matches!(edge.kind, EdgeKind::Calls | EdgeKind::References))
        .filter_map(|(edge, target)| Some((edge.provenance.span.as_ref()?.start.line, target)))
        .collect::<Vec<_>>();
    if calls.len() < MIN_HUB_ARMS {
        return None;
    }
    let span = node.span.as_ref()?;
    let arms = Arms::of(&super::source_text(state, &span.file)?, span);
    let called = calls
        .iter()
        .filter_map(|(line, _)| arms.arm_at(*line))
        .collect::<BTreeSet<_>>();
    (arms.len() >= MIN_HUB_ARMS && called.len() >= MIN_HUB_ARMS).then_some(Hub {
        index,
        arms,
        calls,
    })
}

/// Every key of `hub` whose naming caller sits within `depth` hops of the
/// change: one hop above the hub, two above the handler the walk reached.
fn reaching_keys(
    state: &RepositoryState,
    hub: &Hub,
    distance: &BTreeMap<NodeIndex, u64>,
    depth: u64,
    found: &mut Dispatch,
) {
    let graph = state.graph();
    let Some(node) = graph.node_at(hub.index) else {
        return;
    };
    let name = qualified(node);
    for (line, target) in &hub.calls {
        let Some(near) = distance
            .get(target)
            .copied()
            .filter(|near| near + 2 <= depth)
        else {
            continue;
        };
        let Some(keys) = hub.arms.keys_at(*line) else {
            continue;
        };
        let via = graph.node_at(*target).map(qualified).unwrap_or_default();
        for key in keys {
            match found.keys.iter_mut().find(|known| known.key == *key) {
                Some(known) if known.distance <= near + 2 => {}
                Some(known) => {
                    known.distance = near + 2;
                    known.via.clone_from(&via);
                }
                None => found.keys.push(DispatchKey {
                    key: key.clone(),
                    hub: name.clone(),
                    via: via.clone(),
                    distance: near + 2,
                }),
            }
        }
        if let Some(span) = node.span.as_ref() {
            found.hub_files.insert(span.file.replace('\\', "/"));
        }
    }
}

/// `path#name`: a declaration named with the file that holds it.
fn qualified(node: &Node) -> String {
    match node.span.as_ref() {
        Some(span) => format!("{}#{}", span.file.replace('\\', "/"), node.label),
        None => node.label.clone(),
    }
}
