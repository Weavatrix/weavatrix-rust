use super::texts::FileTexts;
use crate::engine::RepositoryState;
use blazingly_json::{Value, json};
use weavatrix_graph::Graph;

/// Lazily read source from the same immutable tree used for a revision graph.
pub(super) struct RevisionText {
    #[cfg(feature = "git")]
    repo: weavatrix_git::Repository,
    #[cfg(feature = "git")]
    blobs: std::collections::BTreeMap<Vec<u8>, weavatrix_git::ObjectId>,
}

impl RevisionText {
    #[cfg(feature = "git")]
    pub(super) fn open(state: &RepositoryState, reference: &str) -> Option<Self> {
        let repo = weavatrix_git::Repository::open(state.root()).ok()?;
        let revision = crate::operations::history::resolve_revision(&repo, reference).ok()?;
        let snapshot = repo.snapshot(&revision.to_string()).ok()?;
        let blobs = snapshot
            .entries
            .into_iter()
            .filter(|entry| entry.kind == weavatrix_git::EntryKind::Blob)
            .map(|entry| (entry.path, entry.id))
            .collect();
        Some(Self { repo, blobs })
    }

    #[cfg(not(feature = "git"))]
    pub(super) fn open(_state: &RepositoryState, _reference: &str) -> Option<Self> {
        None
    }

    #[cfg(feature = "git")]
    pub(super) fn text(&self, path: &str) -> Option<String> {
        let object = self.repo.object(*self.blobs.get(path.as_bytes())?).ok()?;
        String::from_utf8(object.data).ok()
    }

    #[cfg(not(feature = "git"))]
    #[allow(
        clippy::unused_self,
        reason = "keep one revision reader interface across feature sets"
    )]
    pub(super) fn text(&self, _path: &str) -> Option<String> {
        None
    }
}

pub(super) fn load_graph(
    state: &RepositoryState,
    revision: Option<&str>,
    required: bool,
    unresolved: &mut Vec<Value>,
) -> Option<Graph> {
    let revision = revision?;
    match snapshot(state, revision) {
        Ok(graph) => Some(graph),
        Err(error) if required => {
            unresolved.push(json!({
                "reason": "baseline_unavailable",
                "revision": revision,
                "note": error
            }));
            None
        }
        Err(_) => None,
    }
}

pub(super) fn load_texts(
    state: &RepositoryState,
    files: &[String],
    base_ref: &str,
    head_rev: &str,
    texts: &mut FileTexts,
) {
    if files.is_empty() {
        return;
    }
    let base = RevisionText::open(state, base_ref);
    let head = (head_rev != "WORKTREE")
        .then(|| RevisionText::open(state, head_rev))
        .flatten();
    for path in files {
        if let Some(text) = base.as_ref().and_then(|revision| revision.text(path)) {
            texts.base.insert(path.clone(), text);
        }
        let text = if head_rev == "WORKTREE" {
            std::fs::read_to_string(state.root().join(path)).ok()
        } else {
            head.as_ref().and_then(|revision| revision.text(path))
        };
        if let Some(text) = text {
            texts.head.insert(path.clone(), text);
        }
    }
}

#[cfg(feature = "git")]
fn snapshot(state: &RepositoryState, revision: &str) -> Result<Graph, String> {
    let repository =
        weavatrix_git::Repository::open(state.root()).map_err(|error| error.to_string())?;
    let id = crate::operations::history::resolve_revision(&repository, revision)?;
    crate::operations::history::revision::revision_graph(
        &crate::analyzer::Analyzer::default(),
        &repository,
        state,
        id,
    )
}

#[cfg(not(feature = "git"))]
fn snapshot(_state: &RepositoryState, _revision: &str) -> Result<Graph, String> {
    Err("git capability is not compiled".to_owned())
}
