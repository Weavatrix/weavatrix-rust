//! Whether a route was written by production code or only by a test.
//!
//! A route string inside a test (a fixture written as a string literal in a
//! `#[test]` function, a server started by a test file) is still an endpoint
//! node, and with `include_classified` it is visible. It must not be traced as
//! if production served it.

use crate::engine::RepositoryState;
use crate::operations::{health, node_is_visible, node_path};
use blazingly_json::{Value, json};
use weavatrix_graph::{AttributeValue, EdgeKind, GraphView, Node, NodeIndex, SourceSpan};

/// Whether every `exposes` edge of `endpoint` is test evidence.
pub(super) fn is_test_sourced(state: &RepositoryState, endpoint: NodeIndex) -> bool {
    let mut exposed = false;
    for (source, span) in exposures(state, endpoint) {
        exposed = true;
        if !is_test_evidence(state, source, span.as_ref()) {
            return false;
        }
    }
    exposed
}

/// The exposing sources the caller's `include_*` options show, then of those
/// the production evidence, unless every one of them is test evidence.
pub(super) fn production_sources(
    state: &RepositoryState,
    args: &Value,
    endpoint: NodeIndex,
    sources: Vec<NodeIndex>,
) -> Vec<NodeIndex> {
    let visible = sources
        .iter()
        .copied()
        .filter(|source| node_is_visible(state, source.index(), args))
        .collect::<Vec<_>>();
    let sources = if visible.is_empty() { sources } else { visible };
    let production = sources
        .iter()
        .copied()
        .filter(|source| {
            exposures(state, endpoint).any(|(from, span)| {
                from == *source && !is_test_evidence(state, from, span.as_ref())
            })
        })
        .collect::<Vec<_>>();
    if production.is_empty() {
        sources
    } else {
        production
    }
}

fn exposures(
    state: &RepositoryState,
    endpoint: NodeIndex,
) -> impl Iterator<Item = (NodeIndex, Option<SourceSpan>)> + '_ {
    state
        .graph()
        .incoming_edges(endpoint)
        .filter_map(|edge| state.graph().edge_at(edge))
        .filter(|edge| edge.kind == EdgeKind::Exposes)
        .filter_map(|edge| {
            let source = state.graph().node_index(edge.source.as_str())?;
            Some((source, edge.provenance.span.clone()))
        })
}

fn is_test_evidence(state: &RepositoryState, source: NodeIndex, span: Option<&SourceSpan>) -> bool {
    let Some(node) = state.graph().node_at(source) else {
        return false;
    };
    test_only(node)
        || node_path(node).is_some_and(is_test_path)
        || span.is_some_and(|span| inside_test_symbol(state, span))
}

fn test_only(node: &Node) -> bool {
    matches!(
        node.attributes.get("test_only"),
        Some(AttributeValue::Bool(true))
    )
}

/// A test path is hidden even when classified paths are shown.
fn is_test_path(path: &str) -> bool {
    !health::path_is_visible(path, &json!({"include_classified": true}))
}

/// The span lies inside a test-only declaration of its file, such as a
/// string literal in a `#[test]` function.
fn inside_test_symbol(state: &RepositoryState, span: &SourceSpan) -> bool {
    let Some(file) = state.graph().node_index(&format!("file:{}", span.file)) else {
        return false;
    };
    state
        .graph()
        .outgoing_edges(file)
        .filter_map(|edge| state.graph().edge_at(edge))
        .filter(|edge| edge.kind == EdgeKind::Contains)
        .filter_map(|edge| state.graph().node(edge.target.as_str()))
        .any(|symbol| {
            test_only(symbol)
                && symbol.span.as_ref().is_some_and(|extent| {
                    extent.start.line <= span.start.line && span.start.line <= extent.end.line
                })
        })
}
