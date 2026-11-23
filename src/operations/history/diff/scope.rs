//! The `path` scope of a graph diff: one file, or every file under a
//! directory.

use blazingly_json::Value;
use weavatrix_graph::{Edge, Graph, Node};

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
            .any(|id| self.holds(&super::owning_file(baseline, target, id)))
    }
}

/// Whether `scope` (if any) keeps this node.
pub(super) fn keeps_node(scope: Option<&Scope>, node: &Node) -> bool {
    scope.is_none_or(|scope| scope.holds_node(node))
}

/// Whether `scope` (if any) keeps this edge.
pub(super) fn keeps_edge(
    scope: Option<&Scope>,
    (baseline, target): (&Graph, &Graph),
    edge: &Edge,
) -> bool {
    scope.is_none_or(|scope| scope.holds_edge(baseline, target, edge))
}
