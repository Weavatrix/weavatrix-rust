use super::revision::revision_graph;
use crate::analyzer::Analyzer;
use crate::engine::RepositoryState;
use crate::operations::{arg_str, optional_str, optional_u64};
use blazingly_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use weavatrix_git::Repository;
use weavatrix_graph::{Edge, Graph, Node};

mod edges;
mod nodes;
mod scope;

use scope::Scope;

pub(super) fn graph_diff(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    let repository = Repository::open(state.root()).map_err(|error| error.to_string())?;
    let (base_ref, head_ref) = super::base_head(
        arg_str(args, "base_ref")?,
        optional_str(args, "head_ref")?,
        "head_ref",
    )?;
    let base = super::resolve_revision(&repository, &base_ref)?;
    let analyzer = Analyzer::default();
    let baseline = revision_graph(&analyzer, &repository, state, base)?;
    // Six arrays share this cap, and a node carries its attributes and span,
    // so a hundred each is a six-figure token answer for a ten-commit range.
    // `counts` stays exact, so a smaller sample hides nothing.
    let max = usize::try_from(optional_u64(args, "max_results")?.unwrap_or(25))
        .map_err(|_| "max_results is too large")?;
    let budget = crate::operations::token_budget::requested(args)?;
    let detailed = match optional_str(args, "detail")?.unwrap_or("file_pairs") {
        "file_pairs" => false,
        "edges" => true,
        other => {
            return Err(format!(
                "unknown detail {other:?}; expected file_pairs or edges"
            ));
        }
    };

    // `path` keeps the nodes whose file is under it and the edges that touch one.
    let scope;
    let mut report = if let Some(head_ref) = head_ref.as_deref() {
        let head = super::resolve_revision(&repository, head_ref)?;
        let target = revision_graph(&analyzer, &repository, state, head)?;
        let base_text = base.to_string();
        let head_text = head.to_string();
        scope = Scope::parse(args, state.root(), [&baseline, &target])?;
        compare(
            (&baseline, &target),
            &base_text,
            &head_text,
            "immutable_git_revision",
            &BTreeSet::new(),
            (max, detailed, scope.as_ref()),
        )
    } else {
        let base_text = base.to_string();
        let unchanged = super::revision::worktree::resized_line_ending_only(
            state,
            &repository,
            &analyzer,
            base,
            &baseline,
        )?;
        scope = Scope::parse(args, state.root(), [&baseline, state.graph()])?;
        compare(
            (&baseline, state.graph()),
            &base_text,
            "WORKTREE",
            "analyzed_worktree",
            &unchanged,
            (max, detailed, scope.as_ref()),
        )
    };
    if let (Some(scope), Some(object)) = (&scope, report.as_object_mut()) {
        object.insert("path".to_owned(), json!(scope.as_str()));
    }
    crate::operations::token_budget::fit(
        &mut report,
        budget,
        &[
            "/nodes/changed",
            "/edges/by_file",
            "/edges/added",
            "/edges/removed",
            "/nodes/added",
            "/nodes/removed",
            "/nodes/moved",
        ],
    );
    Ok(report)
}

/// Explains `relocations`; the counts above it exclude what it counts.
const RELOCATION_RULE: &str = "symbol ids encode their start line, so a node only one side \
     has is first paired by file, kind and id without the position (namesakes by content, then \
     in order of occurrence; an uneven group stays unpaired). A pair with identical content and \
     start column is a line shift: counted here, not listed. Any other pair is in nodes.changed \
     with matched_by line_free_id. The one removed and the one added declaration with the same \
     kind and declaration-text fingerprint in another file or under another name are in \
     nodes.moved, or in nodes.changed with matched_by fingerprint when the start column changed \
     too (text before the name, such as visibility). Edges are compared after renaming paired \
     endpoints; one that differs only in its provenance line and column is counted in \
     edges_line_shifted";

/// The structural diff of two graphs. Nodes owned by a file in `unchanged`
/// are compared without the attributes that carry its byte length or
/// line-ending-sensitive fingerprints: Git holds that file unchanged.
fn compare(
    (baseline, target): (&Graph, &Graph),
    base: &str,
    head: &str,
    target_kind: &str,
    unchanged: &BTreeSet<String>,
    (max, detailed, scope): (usize, bool, Option<&Scope>),
) -> Value {
    let nodes = nodes::classify(baseline, target, unchanged, scope);
    let edge_delta = edges::classify((baseline, target), &nodes.renamed, scope);
    let (added_edges, removed_edges) = (edge_delta.added, edge_delta.removed);
    let edges = if detailed {
        json!({
            "detail": "edges",
            "added": added_edges.iter().copied().take(max).collect::<Vec<&Edge>>(),
            "removed": removed_edges.iter().copied().take(max).collect::<Vec<&Edge>>()
        })
    } else {
        // One edge serializes to roughly three hundred bytes of provenance,
        // and a ten-commit range moves thousands of them: on this repository
        // the edge lists were 88% of the whole answer. Rolled up to the file
        // pairs they connect, the same churn is the structural story a caller
        // asked for, and it is an order of magnitude smaller.
        json!({
            "detail": "file_pairs",
            "by_file": file_pairs(baseline, target, &added_edges, &removed_edges, max),
            "note": "pass detail=edges for individual edges with provenance"
        })
    };
    json!({
        "status": "COMPLETE",
        "git_evidence": {"present": true},
        "base": base,
        "head": head,
        "target_kind": target_kind,
        "counts": {
            "nodes_added": nodes.added.len(),
            "nodes_removed": nodes.removed.len(),
            "nodes_changed": nodes.changed.len(),
            "edges_added": added_edges.len(),
            "edges_removed": removed_edges.len()
        },
        "relocations": {
            "nodes_line_shifted": nodes.line_shifted,
            "nodes_moved": nodes.moved.len(),
            "edges_line_shifted": edge_delta.line_shifted,
            "rule": RELOCATION_RULE
        },
        "nodes": {
            "added": nodes.added.into_iter().take(max).collect::<Vec<_>>(),
            "removed": nodes.removed.into_iter().take(max).collect::<Vec<_>>(),
            "changed": nodes.changed.into_iter().take(max).collect::<Vec<_>>(),
            "moved": nodes.moved.into_iter().take(max).collect::<Vec<_>>()
        },
        "edges": edges,
        "completeness": "COMPLETE_FOR_SUPPORTED_LANGUAGES",
        "source_mutation": "NONE",
        "git_process": "NONE"
    })
}

/// Edge churn rolled up to the files the endpoints live in.
///
/// A moved symbol re-creates every edge it owns, so the raw delta is dominated
/// by churn that says nothing a caller can act on. The file pair does: it is
/// the coupling that appeared or disappeared between two revisions.
fn file_pairs(
    baseline: &Graph,
    target: &Graph,
    added: &[&Edge],
    removed: &[&Edge],
    max: usize,
) -> Vec<Value> {
    let mut pairs = BTreeMap::<(String, String, String), (usize, usize)>::new();
    for (edges, added_side) in [(added, true), (removed, false)] {
        for edge in edges {
            let key = (
                owning_file(baseline, target, edge.source.as_str()),
                owning_file(baseline, target, edge.target.as_str()),
                edge.kind.as_str().to_owned(),
            );
            let counts = pairs.entry(key).or_insert((0, 0));
            if added_side {
                counts.0 += 1;
            } else {
                counts.1 += 1;
            }
        }
    }
    let mut rolled = pairs.into_iter().collect::<Vec<_>>();
    rolled.sort_by(|left, right| {
        (right.1.0 + right.1.1)
            .cmp(&(left.1.0 + left.1.1))
            .then_with(|| left.0.cmp(&right.0))
    });
    rolled
        .into_iter()
        .take(max)
        .map(|((from, to, relation), (added, removed))| {
            json!({
                "from": from,
                "to": to,
                "relation": relation,
                "added": added,
                "removed": removed
            })
        })
        .collect()
}

/// The file a node's evidence comes from, in whichever revision still has it.
pub(super) fn owning_file(baseline: &Graph, target: &Graph, id: &str) -> String {
    for graph in [target, baseline] {
        if let Some(node) = graph.node(id) {
            if let Some(path) = crate::operations::node_path(node) {
                return path.to_owned();
            }
            return node.label.clone();
        }
    }
    id.to_owned()
}

/// Immutable Git snapshots carry blob IDs while the scanner carries SHA-256
/// content fingerprints. Both are valid evidence, but comparing their raw
/// strings would mark every unchanged file node as structurally changed.
pub(in crate::operations) fn nodes_differ(baseline: &Node, target: &Node) -> bool {
    nodes_differ_ignoring(baseline, target, &[])
}

/// Attributes derived from raw bytes: a file's length and a declaration's
/// source fingerprint. Line numbers, names and edges are the same for an LF
/// blob and its CRLF checkout.
const BYTE_SENSITIVE: &[&str] = &["bytes", "source_fingerprint"];

fn nodes_differ_ignoring(baseline: &Node, target: &Node, ignored: &[&str]) -> bool {
    if baseline.kind != target.kind
        || baseline.id != target.id
        || baseline.label != target.label
        || baseline.language != target.language
        || baseline.span != target.span
    {
        return true;
    }
    let compared = |name: &str| name != "content_hash" && !ignored.contains(&name);
    let baseline_len = baseline
        .attributes
        .keys()
        .filter(|name| compared(name))
        .count();
    let target_len = target
        .attributes
        .keys()
        .filter(|name| compared(name))
        .count();
    baseline_len != target_len
        || baseline
            .attributes
            .iter()
            .any(|(name, value)| compared(name) && target.attributes.get(name) != Some(value))
}
