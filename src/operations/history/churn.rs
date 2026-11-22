//! Edge churn by file pair, and the `path` scope of a graph diff.

use blazingly_json::{Value, json};
use std::collections::BTreeMap;
use weavatrix_graph::{Edge, Graph, Node};

/// The repository path a diff is limited to: one file, or every file under a
/// directory.
pub(super) struct Scope(String);

impl Scope {
    /// Reads `path`. A path that names no node in either revision is an error:
    /// an empty diff would read as "nothing changed there".
    pub(super) fn parse(
        args: &Value,
        root: &std::path::Path,
        graphs: [&Graph; 2],
    ) -> Result<Option<Self>, String> {
        let Some(raw) = crate::operations::optional_str(args, "path")? else {
            return Ok(None);
        };
        let scope = Self(crate::operations::repository_path(root, "path", raw)?);
        let known = graphs
            .iter()
            .any(|graph| graph.nodes().iter().any(|node| scope.holds_node(node)));
        if !known {
            return Err(format!(
                "path {:?} matches no file in either revision",
                scope.0
            ));
        }
        Ok(Some(scope))
    }

    pub(super) fn as_str(&self) -> &str {
        &self.0
    }

    fn holds(&self, path: &str) -> bool {
        let path = path.replace('\\', "/");
        path == self.0
            || path
                .strip_prefix(self.0.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
    }

    pub(super) fn holds_node(&self, node: &Node) -> bool {
        crate::operations::node_path(node).is_some_and(|path| self.holds(path))
    }

    /// An edge belongs to the scope when either endpoint's file does.
    pub(super) fn holds_edge(&self, baseline: &Graph, target: &Graph, edge: &Edge) -> bool {
        [edge.source.as_str(), edge.target.as_str()]
            .into_iter()
            .any(|id| self.holds(&owning_file(baseline, target, id)))
    }
}

/// Edge churn rolled up to the files the endpoints live in.
///
/// A moved symbol re-creates every edge it owns, so the raw delta is dominated
/// by churn that says nothing a caller can act on. The file pair does: it is
/// the coupling that appeared or disappeared between two revisions.
pub(super) fn file_pairs(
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
fn owning_file(baseline: &Graph, target: &Graph, id: &str) -> String {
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
