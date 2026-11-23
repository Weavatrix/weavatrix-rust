//! The one revision resolver every Git-reading tool goes through.
//!
//! Git's own syntax, read from the object store without launching Git: full
//! and abbreviated object ids, short ref names in Git's precedence, annotated
//! tags, `~N`, `^N`, `^{type}`, and `A..B` where a tool compares two
//! revisions.

#[cfg_attr(not(feature = "git"), allow(dead_code))]
mod parse;

#[cfg(feature = "git")]
mod ancestry;
#[cfg(feature = "git")]
mod names;
#[cfg(feature = "git")]
mod prefix;

use blazingly_json::{Value, json};
pub(in crate::operations) use parse::split_range;

#[cfg(feature = "git")]
pub(in crate::operations::history) use ancestry::{Start, start};
#[cfg(feature = "git")]
use parse::{Peel, Step};
#[cfg(feature = "git")]
use weavatrix_git::{ObjectId, ObjectKind, Repository};

#[cfg(feature = "git")]
const RANGE_TAKERS: &str = "git_history revision, graph_diff base_ref, change_impact and \
                            select_tests base, and cross_repo_git diff";

/// A base that is written `A..B` becomes base `A` and head `B`. Naming a head
/// as well is refused rather than letting one side silently win.
pub(in crate::operations) fn base_head(
    base: &str,
    head: Option<&str>,
    head_key: &str,
) -> Result<(String, Option<String>), String> {
    match (split_range(base)?, head) {
        (Some(_), Some(head)) => Err(format!(
            "base {base:?} is already a range, and {head_key} {head:?} names a second head; \
             pass either base..head or a single base with {head_key}"
        )),
        (Some((base, head)), None) => Ok((base, Some(head))),
        (None, head) => Ok((base.to_owned(), head.map(str::to_owned))),
    }
}

/// `change_impact` and `select_tests` read `base_ref`/`base` and `head_ref`
/// in several places; a range base is rewritten once into the explicit pair.
pub(in crate::operations) fn expand_range_args(args: &Value) -> Result<Option<Value>, String> {
    let key = if args.get("base_ref").is_some() {
        "base_ref"
    } else {
        "base"
    };
    let Some(base) = args.get(key).and_then(Value::as_str) else {
        return Ok(None);
    };
    if split_range(base)?.is_none() {
        return Ok(None);
    }
    let head = args.get("head_ref").and_then(Value::as_str);
    let (base, Some(head)) = base_head(base, head, "head_ref")? else {
        return Ok(None);
    };
    let mut expanded = args.clone();
    let Some(object) = expanded.as_object_mut() else {
        return Ok(None);
    };
    object.remove("base");
    object.insert("base_ref".to_owned(), json!(base));
    object.insert("head_ref".to_owned(), json!(head));
    Ok(Some(expanded))
}

#[cfg(feature = "git")]
fn single(spec: &str) -> Result<&str, String> {
    if split_range(spec)?.is_some() {
        return Err(format!(
            "{spec:?} is a range, and this argument takes a single revision; ranges are accepted \
             by {RANGE_TAKERS}"
        ));
    }
    Ok(spec)
}

/// The object `spec` names, without peeling a final tag: a blob or tree id
/// stays itself.
#[cfg(feature = "git")]
pub(in crate::operations) fn resolve_object(
    repository: &Repository,
    spec: &str,
) -> Result<ObjectId, String> {
    let (name, steps) = parse::parse(single(spec.trim())?)?;
    let mut id = names::resolve(repository, name)?;
    for step in steps {
        id = match step {
            Step::Parent(0) => peel(repository, id, Peel::Commit, spec)?,
            Step::Parent(number) => {
                let commit = peel(repository, id, Peel::Commit, spec)?;
                let parents = parents(repository, commit)?;
                let parent = parents.get(number - 1).copied().ok_or_else(|| {
                    format!(
                        "{spec:?}: commit {commit} has {} parent(s), so it has no parent {number}",
                        parents.len()
                    )
                })?;
                names::present(repository, parent, spec)?
            }
            Step::Ancestor(hops) => {
                let mut commit = peel(repository, id, Peel::Commit, spec)?;
                for _ in 0..hops {
                    commit = first_parent(repository, commit)?;
                    commit = names::present(repository, commit, spec)?;
                }
                commit
            }
            Step::Peel(kind) => peel(repository, id, kind, spec)?,
        };
    }
    Ok(id)
}

/// The commit `spec` names; an annotated tag is peeled to its commit.
#[cfg(feature = "git")]
pub(in crate::operations) fn resolve_revision(
    repository: &Repository,
    spec: &str,
) -> Result<ObjectId, String> {
    let id = resolve_object(repository, spec)?;
    peel(repository, id, Peel::Commit, spec)
}

#[cfg(feature = "git")]
pub(in crate::operations) fn first_parent(
    repository: &Repository,
    id: ObjectId,
) -> Result<ObjectId, String> {
    parents(repository, id)?
        .first()
        .copied()
        .ok_or_else(|| format!("commit {id} has no parent"))
}

#[cfg(feature = "git")]
fn parents(repository: &Repository, id: ObjectId) -> Result<Vec<ObjectId>, String> {
    Ok(repository
        .commit_metadata(id)
        .map_err(|error| error.to_string())?
        .parents)
}

/// Follows annotated tags (and a commit to its tree) until `target` is met.
#[cfg(feature = "git")]
fn peel(
    repository: &Repository,
    mut id: ObjectId,
    target: Peel,
    spec: &str,
) -> Result<ObjectId, String> {
    let max_depth = repository.limits().max_ref_depth;
    for _ in 0..=max_depth {
        let kind = repository
            .object(id)
            .map_err(|error| format!("{spec:?}: {error}"))?
            .kind;
        let done = match (target, kind) {
            (Peel::Tag, ObjectKind::Tag) => true,
            (Peel::Tag, _) => false,
            (_, ObjectKind::Tag) => {
                id = repository
                    .tag(id)
                    .map_err(|error| error.to_string())?
                    .target;
                continue;
            }
            (Peel::Any, _)
            | (Peel::Commit, ObjectKind::Commit)
            | (Peel::Tree, ObjectKind::Tree)
            | (Peel::Blob, ObjectKind::Blob) => true,
            (Peel::Tree, ObjectKind::Commit) => {
                id = repository
                    .commit_metadata(id)
                    .map_err(|error| error.to_string())?
                    .tree;
                true
            }
            _ => false,
        };
        if done {
            return Ok(id);
        }
        return Err(format!(
            "{spec:?} resolves to {} object {id}, which is not a {}",
            kind.as_str(),
            match target {
                Peel::Commit => "commit",
                Peel::Tree => "tree",
                Peel::Blob => "blob",
                Peel::Tag => "tag",
                Peel::Any => "object",
            }
        ));
    }
    Err(format!("{spec:?}: tag chain is longer than {max_depth}"))
}
