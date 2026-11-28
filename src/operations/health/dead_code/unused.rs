//! Functions inside reachable files that nothing calls or references.
//!
//! A reachable file keeps every symbol it contains reachable, so a private
//! function nobody calls was never a candidate. Here a function counts as
//! unused when no edge other than its file's containment or its own
//! recursion points at it and no other file's `use` names it. Functions
//! other code reaches without a visible edge stay out: test functions,
//! `main`, and the exported surface of an entry file (a library crate root,
//! a package entry).
//!
//! Only Rust functions the `syn` adapter read and JavaScript or TypeScript
//! functions are reviewed; see [`Review::reviewable`]. Methods are not: a
//! method call resolves only when its receiver's type is known, and a trait
//! or trait-impl method is called through the trait, so a missing edge to a
//! method is not evidence that it is unused.

use super::{Finding, flag, type_only_import};
use crate::engine::RepositoryState;
use std::collections::BTreeSet;
use weavatrix_graph::{EdgeKind, GraphView, NodeIndex, NodeKind};

const REASON: &str = "in a reachable file, but no call, reference or import names it";
/// The extractor of the `syn`-based Rust adapter.
const RUST_EXTRACTOR: &str = "weavatrix.rust.syn";

pub(super) struct Review<'state> {
    state: &'state RepositoryState,
    entry_files: BTreeSet<&'state str>,
}

impl<'state> Review<'state> {
    pub(super) fn new(
        state: &'state RepositoryState,
        entries: &[&'state weavatrix_graph::Node],
    ) -> Self {
        Self {
            state,
            entry_files: entries.iter().map(|node| node.label.as_str()).collect(),
        }
    }

    /// A finding for a function in a reachable file that nothing uses:
    /// 85 when it is private, 25 when it is exported, since an export can
    /// have consumers outside the repository.
    pub(super) fn unused_function(
        &self,
        index: NodeIndex,
        node: &weavatrix_graph::Node,
    ) -> Option<Finding> {
        if node.kind != NodeKind::Function
            || flag(node, "test_only")
            || node.label == "main"
            || !self.reviewable(index, node)
        {
            return None;
        }
        let exported = flag(node, "exported");
        if exported
            && self
                .entry_files
                .contains(crate::operations::node_path(node)?)
        {
            return None;
        }
        let used = self.state.graph().incoming_at(index).any(|edge| {
            edge.kind != EdgeKind::Contains && !type_only_import(edge) && edge.source != node.id
        });
        if used || self.named_by_import(node) || self.declared_twice(node) {
            return None;
        }
        let (confidence, score) = if exported { ("low", 25) } else { ("high", 85) };
        Some(Finding {
            confidence,
            score,
            reason: REASON,
        })
    }

    /// Whether the extractor that read this function records every way it is
    /// used: the `syn` Rust adapter, and the JavaScript and TypeScript pass
    /// that references a function named as a value. The token-level readers
    /// of other languages, and of Rust in a build without `lang-rust`, read
    /// an `impl` method as a free function and miss calls a real parser sees.
    fn reviewable(&self, index: NodeIndex, node: &weavatrix_graph::Node) -> bool {
        match node.language.as_deref() {
            Some("javascript" | "typescript") => true,
            Some("rust") => self.state.graph().incoming_at(index).any(|edge| {
                edge.kind == EdgeKind::Contains && edge.provenance.extractor == RUST_EXTRACTOR
            }),
            _ => false,
        }
    }

    /// Whether its file declares another function of the same name: local
    /// helpers (`const fn = async () => ..` in several functions) and
    /// `#[cfg]`-exclusive variants. A use of that name cannot be attributed to
    /// one of them, so the missing edge proves nothing.
    fn declared_twice(&self, node: &weavatrix_graph::Node) -> bool {
        let graph = self.state.graph();
        let Some(file) = crate::operations::node_path(node)
            .and_then(|path| graph.node_index(&format!("file:{path}")))
        else {
            return false;
        };
        graph
            .outgoing_edges(file)
            .filter(|edge| {
                graph
                    .edge_at(*edge)
                    .is_some_and(|edge| edge.kind == EdgeKind::Contains)
            })
            .filter_map(|edge| graph.edge_endpoints(edge))
            .filter_map(|endpoints| graph.node_at(endpoints.target()))
            .filter(|other| other.kind == NodeKind::Function && other.label == node.label)
            .nth(1)
            .is_some()
    }

    /// Whether another file's `use` or `pub use` names this function:
    /// `pub use blob::read_blob;` beside a `#[cfg]`-exclusive fallback of the
    /// same name binds calls to the fallback, yet the re-export is the item a
    /// build with the feature calls.
    fn named_by_import(&self, node: &weavatrix_graph::Node) -> bool {
        let Some(path) = crate::operations::node_path(node) else {
            return false;
        };
        let graph = self.state.graph();
        let Some(file) = graph.node_index(&format!("file:{path}")) else {
            return false;
        };
        graph.incoming_at(file).any(|edge| {
            matches!(edge.kind, EdgeKind::Imports | EdgeKind::ReExports)
                && edge.source.as_str() != format!("file:{path}")
                && edge
                    .provenance
                    .detail
                    .as_deref()
                    .and_then(|detail| detail.rsplit_once("specifier: "))
                    .and_then(|(_, specifier)| specifier.split(" as ").next())
                    .and_then(|specifier| specifier.trim().rsplit("::").next())
                    == Some(node.label.as_str())
        })
    }
}
