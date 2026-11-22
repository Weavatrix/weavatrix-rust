pub(super) use super::kind::ChangeKind;
use super::texts::{FileTexts, code_only};
use crate::operations::{node_match, node_path};
use blazingly_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use weavatrix_graph::{AttributeValue, Graph, Node, NodeKind};

pub(super) struct SymbolChange {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub path: Option<String>,
    pub change: ChangeKind,
    pub use_baseline: bool,
    pub coarse: bool,
}

pub(super) fn diff(
    baseline: Option<&Graph>,
    candidate: &Graph,
    files: &[String],
    texts: &mut FileTexts,
    file_query: bool,
) -> (Vec<SymbolChange>, bool) {
    let Some(baseline) = baseline else {
        if file_query {
            let nodes = in_files(candidate, files);
            let mut seeds = Vec::new();
            for path in files {
                let mapped = nodes.iter().any(|node| {
                    node.kind != NodeKind::File && node_path(node) == Some(path.as_str())
                });
                if !mapped {
                    continue;
                }
                for node in &nodes {
                    if scope_seed(node) && node_path(node) == Some(path.as_str()) {
                        seeds.push(record(node, ChangeKind::FileScope, false, false));
                    }
                }
            }
            if !seeds.is_empty() {
                return (seeds, false);
            }
        }
        return (file_seeds(candidate, files), true);
    };
    let before = in_files(baseline, files);
    let after = in_files(candidate, files);
    let mut changes = measured(&before, &after, texts);
    // Any real symbol diff, including a comment-only edit, is the measured
    // change. File-scope seeds apply only when the caller named the file and
    // the baseline and candidate declare the same symbols.
    let touched_files = changes
        .iter()
        .filter_map(|item| item.path.clone())
        .collect::<BTreeSet<_>>();
    for path in files {
        if touched_files.contains(path) {
            continue;
        }
        let mapped = after
            .iter()
            .any(|node| node.kind != NodeKind::File && node_path(node) == Some(path.as_str()));
        if mapped {
            if file_query {
                let before = changes.len();
                for node in &after {
                    if scope_seed(node) && node_path(node) == Some(path.as_str()) {
                        changes.push(record(node, ChangeKind::FileScope, false, false));
                    }
                }
                if changes.len() > before {
                    continue;
                }
            } else {
                continue;
            }
        }
        if let Some(file) = after
            .iter()
            .find(|node| node.kind == NodeKind::File && node.label == *path)
        {
            changes.push(record(file, ChangeKind::FileLevel, false, true));
        }
    }
    (changes, false)
}

/// Declarations that differ between the two sides of the changed files. Same
/// id first; what only one side has is paired by line-free identity, so a
/// declaration that moved is a line shift, not a removal and an addition. An
/// ambiguous pairing stays removed and added.
fn measured(before: &[&Node], after: &[&Node], texts: &mut FileTexts) -> Vec<SymbolChange> {
    let mut changes = Vec::new();
    let after_ids = after
        .iter()
        .map(|node| (node.id.as_str(), *node))
        .collect::<BTreeMap<_, _>>();
    let before_ids = before
        .iter()
        .map(|node| node.id.as_str())
        .collect::<BTreeSet<_>>();
    let mut removed = Vec::new();
    for node in before.iter().filter(|node| node.kind != NodeKind::File) {
        match after_ids.get(node.id.as_str()) {
            Some(matched) => {
                if let Some(kind) = classify(node, matched, texts) {
                    changes.push(record(matched, kind, false, false));
                }
            }
            None => removed.push(*node),
        }
    }
    let added = after
        .iter()
        .copied()
        .filter(|node| node.kind != NodeKind::File && !before_ids.contains(node.id.as_str()))
        .collect::<Vec<_>>();
    let matching = node_match::pair(&removed, &added);
    for pair in &matching.pairs {
        // The only declaration on each side with this exact text, in another
        // file or under another name: callers must follow it.
        let kind = match pair.basis {
            node_match::Basis::Content => Some(ChangeKind::Relocated),
            node_match::Basis::Location => classify(pair.before, pair.after, texts),
        };
        if let Some(kind) = kind {
            changes.push(record(pair.after, kind, false, false));
        }
    }
    for node in matching.removed {
        changes.push(record(node, ChangeKind::Removed, true, false));
    }
    for node in matching.added {
        changes.push(record(node, ChangeKind::Added, false, false));
    }
    changes
}

pub(super) fn to_json(item: &SymbolChange) -> Value {
    json!({
        "id": item.id,
        "label": item.label,
        "kind": item.kind,
        "path": item.path,
        "change": item.change.as_str(),
        "revision": if item.use_baseline { "base" } else { "candidate" },
        "coarse": item.coarse
    })
}

fn scope_seed(node: &Node) -> bool {
    matches!(
        node.kind,
        NodeKind::Function
            | NodeKind::Method
            | NodeKind::Struct
            | NodeKind::Enum
            | NodeKind::Trait
            | NodeKind::TypeAlias
            | NodeKind::Constant
    )
}

fn file_seeds(graph: &Graph, files: &[String]) -> Vec<SymbolChange> {
    files
        .iter()
        .filter_map(|path| {
            graph
                .nodes()
                .iter()
                .find(|node| node.kind == NodeKind::File && node.label == *path)
                .map(|node| record(node, ChangeKind::FileLevel, false, true))
        })
        .collect()
}

fn in_files<'a>(graph: &'a Graph, files: &[String]) -> Vec<&'a Node> {
    let wanted = files.iter().map(String::as_str).collect::<BTreeSet<_>>();
    graph
        .nodes()
        .iter()
        .filter(|node| node_path(node).is_some_and(|path| wanted.contains(path)))
        .collect()
}

fn classify(before: &Node, after: &Node, texts: &mut FileTexts) -> Option<ChangeKind> {
    if before.label != after.label || before.kind != after.kind {
        return Some(ChangeKind::Signature);
    }
    if exported(before) != exported(after) {
        return Some(ChangeKind::Export);
    }
    // Equal declaration text, or, for a node without one (an owner-scoped
    // domain node), equal content: the node only moved.
    let unmoved = match (fingerprint(before), fingerprint(after)) {
        (Some(left), Some(right)) => left == right,
        (None, None) => node_match::same_content(before, after),
        _ => false,
    };
    if unmoved {
        if node_path(before) != node_path(after) {
            return Some(ChangeKind::Relocated);
        }
        // The text before the name changed on the declaration line, such as
        // `fn f` becoming `pub(super) fn f`: not a pure move.
        if !node_match::same_column(before, after) {
            return Some(ChangeKind::Signature);
        }
        return (before.span != after.span).then_some(ChangeKind::LineShift);
    }
    if !declaration_changed(before, after) {
        return None;
    }
    match (texts.slice(before, true), texts.slice(after, false)) {
        (Some(left), Some(right)) if code_only(&left) == code_only(&right) => {
            Some(ChangeKind::DocOnly)
        }
        _ => Some(ChangeKind::Body),
    }
}

fn record(node: &Node, change: ChangeKind, use_baseline: bool, coarse: bool) -> SymbolChange {
    SymbolChange {
        id: node.id.as_str().to_owned(),
        label: node.label.clone(),
        kind: node.kind.as_str().to_owned(),
        path: node_path(node).map(str::to_owned),
        change,
        use_baseline,
        coarse,
    }
}

fn fingerprint(node: &Node) -> Option<&str> {
    match node.attributes.get("source_fingerprint") {
        Some(AttributeValue::String(value)) => Some(value.as_str()),
        _ => None,
    }
}

fn exported(node: &Node) -> bool {
    matches!(
        node.attributes.get("exported"),
        Some(AttributeValue::Bool(true))
    )
}

fn declaration_changed(before: &Node, after: &Node) -> bool {
    before.kind != after.kind
        || before.id != after.id
        || before.label != after.label
        || before.language != after.language
        || before.span != after.span
        || before
            .attributes
            .iter()
            .filter(|(name, _)| name.as_str() != "content_hash")
            .any(|(name, value)| after.attributes.get(name) != Some(value))
}
