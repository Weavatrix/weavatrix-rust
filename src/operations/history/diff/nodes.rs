//! Node churn between two graphs, with line shifts and moves told apart from
//! real additions, removals and edits.

use super::{BYTE_SENSITIVE, nodes_differ_ignoring};
use crate::operations::node_match::{self, Basis};
use crate::operations::node_path;
use blazingly_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use weavatrix_graph::{Graph, Node};

pub(super) struct NodeDelta<'g> {
    pub added: Vec<&'g Node>,
    pub removed: Vec<&'g Node>,
    /// `{"change": "modified", "matched_by", "before", "after"}` rows.
    pub changed: Vec<Value>,
    /// Identical declarations that changed file or name.
    pub moved: Vec<Value>,
    /// Nodes whose content is identical and whose only difference is where
    /// they start: an id-equal node with a new span, or a pair whose ids
    /// differ only in the encoded position.
    pub line_shifted: usize,
    /// Every paired baseline id and the candidate id it became.
    pub renamed: BTreeMap<&'g str, &'g str>,
}

pub(super) fn classify<'g>(
    baseline: &'g Graph,
    target: &'g Graph,
    unchanged: &BTreeSet<String>,
    scope: Option<&super::Scope>,
) -> NodeDelta<'g> {
    let base_nodes = node_map(baseline, scope);
    let target_nodes = node_map(target, scope);
    let mut delta = NodeDelta {
        added: Vec::new(),
        removed: Vec::new(),
        changed: Vec::new(),
        moved: Vec::new(),
        line_shifted: 0,
        renamed: BTreeMap::new(),
    };
    let mut added = Vec::new();
    for (id, node) in &target_nodes {
        let Some(before) = base_nodes.get(id) else {
            added.push(*node);
            continue;
        };
        let ignored = if node_path(node).is_some_and(|path| unchanged.contains(path)) {
            BYTE_SENSITIVE
        } else {
            &[]
        };
        if !nodes_differ_ignoring(before, node, ignored) {
            continue;
        }
        if only_position_differs(before, node, ignored) {
            delta.line_shifted += 1;
        } else {
            delta.changed.push(changed_row(before, node, "id"));
        }
    }
    let removed = base_nodes
        .iter()
        .filter(|(id, _)| !target_nodes.contains_key(**id))
        .map(|(_, node)| *node)
        .collect::<Vec<_>>();
    let matching = node_match::pair(&removed, &added);
    for pair in &matching.pairs {
        delta
            .renamed
            .insert(pair.before.id.as_str(), pair.after.id.as_str());
        let (before, after) = (pair.before, pair.after);
        match pair.basis {
            Basis::Location if node_match::same_content(before, after) => delta.line_shifted += 1,
            Basis::Location => delta
                .changed
                .push(changed_row(before, after, "line_free_id")),
            // Same body text; a new column means the line before the name
            // changed too (`fn` became `pub(super) fn`): moved and modified.
            Basis::Content if node_match::same_column(before, after) => {
                delta.moved.push(moved_row(before, after));
            }
            Basis::Content => delta
                .changed
                .push(changed_row(before, after, "fingerprint")),
        }
    }
    delta.added = matching.added;
    delta.removed = matching.removed;
    delta
}

/// Same id, and every compared attribute equal: only the span moved.
fn only_position_differs(before: &Node, after: &Node, ignored: &[&str]) -> bool {
    let compared =
        |name: &&String| name.as_str() != "content_hash" && !ignored.contains(&name.as_str());
    before.kind == after.kind
        && before.label == after.label
        && before.language == after.language
        && before
            .attributes
            .iter()
            .filter(|(name, _)| compared(name))
            .eq(after.attributes.iter().filter(|(name, _)| compared(name)))
}

fn changed_row(before: &Node, after: &Node, matched_by: &str) -> Value {
    json!({
        "change": "modified",
        "matched_by": matched_by,
        "before": before,
        "after": after
    })
}

fn moved_row(before: &Node, after: &Node) -> Value {
    json!({
        "change": if before.label == after.label { "moved" } else { "renamed" },
        "kind": after.kind.as_str(),
        "before": {"id": before.id.as_str(), "label": before.label, "file": node_path(before)},
        "after": {"id": after.id.as_str(), "label": after.label, "file": node_path(after)}
    })
}

fn node_map<'g>(graph: &'g Graph, scope: Option<&super::Scope>) -> BTreeMap<&'g str, &'g Node> {
    graph
        .nodes()
        .iter()
        .filter(|node| super::scope::keeps_node(scope, node))
        .map(|node| (node.id.as_str(), node))
        .collect()
}
