//! The most connected declarations: ranked by how many other files reach them.

use crate::engine::RepositoryState;
use crate::operations::arg_u64;
use crate::operations::graph::compact_node;
use blazingly_json::{Value, json};
use weavatrix_graph::{NodeIndex, NodeKind};

pub fn hubs(state: &RepositoryState, args: &Value) -> Value {
    let top = usize::try_from(arg_u64(args, "top_n").unwrap_or(10)).unwrap_or(10);
    let mut visible = Visible::new(state, args);
    let mut nodes = Vec::new();
    for (slot, node) in state.graph().nodes().iter().enumerate() {
        if !hub_candidate(node) || !visible.slot(slot) {
            continue;
        }
        // Degree counts only the neighbours this view shows: a test caller
        // does not make a production hub.
        let index = NodeIndex::new(u32::try_from(slot).unwrap_or(u32::MAX));
        let incoming = state
            .graph()
            .incoming_at(index)
            .filter(|edge| visible.id(edge.source.as_str()))
            .count();
        let outgoing = state
            .graph()
            .outgoing_at(index)
            .filter(|edge| visible.id(edge.target.as_str()))
            .count();
        let outside = outside_files(state, index, node, &mut visible);
        nodes.push((outside, incoming + outgoing, incoming, outgoing, node));
    }
    nodes.sort_unstable_by(|left, right| {
        right
            .0
            .cmp(&left.0)
            .then_with(|| right.1.cmp(&left.1))
            .then_with(|| left.4.id.cmp(&right.4.id))
    });
    json!({
        "hubs": nodes.into_iter().take(top).map(|(_outside, degree, incoming, outgoing, node)| {
            json!({"node": compact_node(node), "degree": degree, "incoming": incoming, "outgoing": outgoing})
        }).collect::<Vec<_>>()
    })
}

const HUB_LABELS: &[&str] = &[
    "String", "Log", "Error", "int", "any", "Object", "Promise", "Map", "Array", "console",
    "number", "string", "boolean",
];

fn hub_candidate(node: &weavatrix_graph::Node) -> bool {
    if matches!(
        node.kind,
        NodeKind::Repository
            | NodeKind::Package
            | NodeKind::File
            | NodeKind::Module
            | NodeKind::Unknown
            | NodeKind::Constant
            | NodeKind::ConfigKey
    ) {
        return false;
    }
    if HUB_LABELS.contains(&node.label.as_str()) {
        return false;
    }
    let Some(span) = node.span.as_ref() else {
        return true;
    };
    let file = span.file.as_str();
    !(ends_with_ignore(file, ".css")
        || ends_with_ignore(file, ".scss")
        || ends_with_ignore(file, ".less"))
}

fn ends_with_ignore(path: &str, suffix: &str) -> bool {
    path.len() >= suffix.len() && path[path.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
}

/// Whether a node is shown under the caller's include flags, memoised per slot.
struct Visible<'state> {
    state: &'state RepositoryState,
    args: &'state Value,
    known: Vec<Option<bool>>,
}

impl<'state> Visible<'state> {
    fn new(state: &'state RepositoryState, args: &'state Value) -> Self {
        Self {
            state,
            args,
            known: vec![None; state.graph().node_count()],
        }
    }

    fn slot(&mut self, slot: usize) -> bool {
        match self.known.get(slot).copied() {
            None => true,
            Some(Some(shown)) => shown,
            Some(None) => {
                let shown = crate::operations::node_is_visible(self.state, slot, self.args);
                self.known[slot] = Some(shown);
                shown
            }
        }
    }

    fn id(&mut self, id: &str) -> bool {
        match self.state.graph().node_index(id) {
            Some(index) => self.slot(index.index()),
            None => true,
        }
    }
}

fn outside_files(
    state: &RepositoryState,
    index: NodeIndex,
    node: &weavatrix_graph::Node,
    visible: &mut Visible<'_>,
) -> usize {
    let mine = node.span.as_ref().map(|span| span.file.as_str());
    let mut files = std::collections::BTreeSet::new();
    for edge in state.graph().incoming_at(index) {
        if !visible.id(edge.source.as_str()) {
            continue;
        }
        let Some(other) = state.graph().node(edge.source.as_str()) else {
            continue;
        };
        let Some(span) = other.span.as_ref() else {
            continue;
        };
        if mine.is_some_and(|file| file == span.file.as_str()) {
            continue;
        }
        files.insert(span.file.as_str());
    }
    files.len()
}
