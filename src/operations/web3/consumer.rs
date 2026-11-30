//! Call-site rows: one first-class row per static consumer, with its
//! location and the artifact it is proven to bind, if any.

use crate::engine::RepositoryState;
use blazingly_json::{Value, json};
use std::collections::HashMap;
use weavatrix_graph::Node;

/// One pass over the graph's edges, so rows do not rescan them per node.
pub(super) struct Index<'a> {
    state: &'a RepositoryState,
    binds: HashMap<&'a str, &'a Node>,
    domains: HashMap<&'a str, Vec<&'a str>>,
    functions: HashMap<&'a str, Vec<&'a Node>>,
}

impl<'a> Index<'a> {
    pub(super) fn build(state: &'a RepositoryState) -> Self {
        let graph = state.graph();
        let mut index = Self {
            state,
            binds: HashMap::new(),
            domains: HashMap::new(),
            functions: HashMap::new(),
        };
        for edge in graph.edges() {
            let (source, target) = (edge.source.as_str(), edge.target.as_str());
            match edge.kind.as_str() {
                "web3.binds" => {
                    if let Some(member) = graph.node(target) {
                        index.binds.insert(source, member);
                    }
                }
                "configures" => {
                    if let Some(domain) = graph.node(target) {
                        index
                            .domains
                            .entry(source)
                            .or_default()
                            .push(domain.label.as_str());
                    }
                }
                _ => {}
            }
        }
        for node in graph.nodes() {
            if matches!(node.kind.as_str(), "function" | "method")
                && let Some(span) = &node.span
            {
                index
                    .functions
                    .entry(span.file.as_str())
                    .or_default()
                    .push(node);
            }
        }
        index
    }

    pub(super) fn state(&self) -> &'a RepositoryState {
        self.state
    }

    /// The member a consumer is proven to call (a `web3.binds` edge).
    pub(super) fn bound(&self, consumer: &str) -> Option<&'a Node> {
        self.binds.get(consumer).copied()
    }

    /// The innermost function or method whose span holds `node`'s span; a
    /// file or the repository never counts.
    pub(super) fn enclosing(&self, node: &Node) -> Option<&'a Node> {
        let span = node.span.as_ref()?;
        let inside = |outer: &weavatrix_graph::SourceSpan| {
            (outer.start.line, outer.start.column) <= (span.start.line, span.start.column)
                && (span.end.line, span.end.column) <= (outer.end.line, outer.end.column)
        };
        self.functions
            .get(span.file.as_str())?
            .iter()
            .filter(|candidate| candidate.id != node.id)
            .filter(|candidate| candidate.span.as_ref().is_some_and(inside))
            .max_by_key(|candidate| {
                candidate
                    .span
                    .as_ref()
                    .map(|outer| (outer.start.line, outer.start.column))
            })
            .copied()
    }

    fn domain(&self, owner: &str, prefix: &str) -> Option<&'a str> {
        self.domains
            .get(owner)?
            .iter()
            .find_map(|label| label.strip_prefix(prefix))
    }

    /// `matched_artifact` only when an edge proves it. Otherwise the reason
    /// the import found nothing, never a path that does not exist.
    pub(super) fn binding(&self, consumer: &Node) -> (String, Option<String>) {
        if let Some(member) = self.bound(consumer.id.as_str()) {
            let file = super::view::file_of(member);
            return ("matched_artifact".to_owned(), Some(file));
        }
        let id = consumer.id.as_str();
        let Some(key) = self.domain(id, "web3.bind:") else {
            return ("unresolved".to_owned(), None);
        };
        let (path, wanted) = key.split_once('#').unwrap_or((key, ""));
        let status = if self.state.graph().node(&format!("file:{path}")).is_none() {
            "artifact_not_found"
        } else if self.members_in(path, wanted) > 1 {
            "ambiguous_member"
        } else {
            "member_not_found"
        };
        (status.to_owned(), None)
    }

    fn members_in(&self, path: &str, wanted: &str) -> usize {
        let name = wanted.rsplit(':').next().unwrap_or(wanted);
        self.state
            .graph()
            .nodes()
            .iter()
            .filter(|node| node.kind.as_str().starts_with("web3.abi."))
            .filter(|node| node.span.as_ref().is_some_and(|span| span.file == path))
            .filter(|node| node.label.split('(').next() == Some(name))
            .count()
    }

    pub(super) fn row(&self, node: &Node) -> Value {
        let id = node.id.as_str();
        let (binding, artifact) = self.binding(node);
        let (needs_kind, needs) = self
            .domain(id, "web3.needs:")
            .and_then(|text| text.split_once(':'))
            .map_or((None, None), |(kind, name)| (Some(kind), Some(name)));
        json!({
            "id": node.id,
            "label": node.label,
            "kind": node.kind,
            "api": self.domain(id, "web3.consumer_api:"),
            "member_kind": needs_kind,
            "member_name": needs,
            "member": self.bound(id).map(|member| member.label.as_str()),
            "file": super::view::file_of(node),
            "line": node.span.as_ref().map(|span| span.start.line),
            "at": super::view::at(node),
            "binding": binding,
            "artifact": artifact,
            "enclosing": self.enclosing(node).map(|owner| json!({
                "id": owner.id,
                "label": owner.label,
                "kind": owner.kind,
                "at": super::view::at(owner)
            })),
            "span": node.span
        })
    }
}
