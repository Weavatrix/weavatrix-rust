//! The commits a range's base excludes: the base and all of its ancestors.

use blazingly_json::{Value, json};
use std::collections::HashSet;
use weavatrix_git::{GitError, ObjectId, Repository};

/// Where a history walk starts, and what it must not list.
pub(in crate::operations::history) struct Start {
    pub tip: ObjectId,
    /// Commits reachable from a range's base; empty for a single revision.
    pub hidden: HashSet<ObjectId>,
    /// `{spec, base, head}` when the revision was written `A..B`.
    pub range: Option<Value>,
}

/// A single revision walks from itself; `A..B` walks from `B` and leaves out
/// every commit reachable from `A`, as `git log A..B` does.
pub(in crate::operations::history) fn start(
    repository: &Repository,
    spec: &str,
) -> Result<Start, String> {
    let Some((base, head)) = super::split_range(spec)? else {
        return Ok(Start {
            tip: super::resolve_revision(repository, spec)?,
            hidden: HashSet::new(),
            range: None,
        });
    };
    let base = super::resolve_revision(repository, &base)?;
    let tip = super::resolve_revision(repository, &head)?;
    Ok(Start {
        tip,
        hidden: ancestors(repository, base)?,
        range: Some(json!({
            "spec": spec,
            "base": base.to_string(),
            "head": tip.to_string()
        })),
    })
}

/// Every commit reachable from `tip` through all parents. A parent missing
/// from the object store is a shallow boundary and ends that line, as it does
/// for Git, whose shallow file grafts those parents away.
///
/// The whole ancestry is read rather than an early-stopping date walk, so the
/// exclusion is exact even when commit dates are skewed.
pub(in crate::operations::history) fn ancestors(
    repository: &Repository,
    tip: ObjectId,
) -> Result<HashSet<ObjectId>, String> {
    let limit = repository.limits().max_history_commits;
    let mut seen = HashSet::from([tip]);
    let mut stack = vec![tip];
    while let Some(id) = stack.pop() {
        let parents = match repository.commit_metadata(id) {
            Ok(commit) => commit.parents,
            Err(GitError::NotFound(_)) => {
                seen.remove(&id);
                continue;
            }
            Err(error) => return Err(error.to_string()),
        };
        for parent in parents {
            if seen.insert(parent) {
                if seen.len() > limit {
                    return Err(GitError::LimitExceeded {
                        resource: "range base ancestry",
                        limit,
                    }
                    .to_string());
                }
                stack.push(parent);
            }
        }
    }
    Ok(seen)
}
