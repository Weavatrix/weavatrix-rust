use super::walk;
use crate::engine::RepositoryState;
use crate::operations::{arg_str, optional_bool, optional_str, optional_u64};
use blazingly_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use weavatrix_git::{HistoryOptions, ObjectId, RepositoryId, RepositorySet};

pub fn cross_repo(_state: &RepositoryState, args: &Value) -> Result<Value, String> {
    let inputs = args
        .get("repositories")
        .and_then(Value::as_array)
        .ok_or_else(|| "repositories must be an array".to_owned())?
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let path = item
                .as_str()
                .or_else(|| item.get("path").and_then(Value::as_str))
                .ok_or_else(|| {
                    "repository path must be a string or an object with path".to_owned()
                })?;
            let name = item
                .get("name")
                .map(|value| {
                    value
                        .as_str()
                        .map(str::to_owned)
                        .ok_or_else(|| "repository.name must be a string".to_owned())
                })
                .transpose()?
                .unwrap_or_else(|| format!("repository-{index}"));
            Ok((name, path.to_owned()))
        })
        .collect::<Result<Vec<_>, String>>()?;
    if inputs.is_empty() {
        return Err("repositories must not be empty".to_owned());
    }
    let set = RepositorySet::open_parallel(inputs).map_err(|error| error.to_string())?;
    let options = HistoryOptions {
        max_commits: usize::try_from(optional_u64(args, "max_commits")?.unwrap_or(1_000))
            .map_err(|_| "max_commits is too large")?,
        first_parent: optional_bool(args, "first_parent")?.unwrap_or(false),
        ..HistoryOptions::default()
    };
    let revision = optional_str(args, "revision")?.unwrap_or("HEAD");
    match optional_str(args, "action")?.unwrap_or("histories") {
        "histories" => {
            let histories = histories(&set, revision, options)?;
            Ok(json!({
                "status": "COMPLETE",
                "git_evidence": {"present": true},
                "action": "histories",
                "revision": revision,
                "repositories": histories.into_iter().map(|history| json!({
                    "name": set.name(history.repository),
                    "head": history.head.to_string(),
                    "history_truncated": history.boundary,
                    "commits": history.commits.into_iter()
                        .map(|id| id.to_string()).collect::<Vec<_>>()
                })).collect::<Vec<_>>()
            }))
        }
        "shared_commits" => shared_commits(&set, revision, options),
        "diff" => diff(&set, args, revision),
        action => Err(format!(
            "cross_repo_git action {action:?} is invalid; expected histories, shared_commits, or diff"
        )),
    }
}

struct History {
    repository: RepositoryId,
    head: ObjectId,
    commits: Vec<ObjectId>,
    /// The walk met a parent that is not in this (shallow) clone.
    boundary: bool,
}

/// One newest-first walk per repository, through the engine's walker so a
/// shallow clone ends its history at the boundary instead of failing.
fn histories(
    set: &RepositorySet,
    revision: &str,
    options: HistoryOptions,
) -> Result<Vec<History>, String> {
    let hidden = HashSet::new();
    std::thread::scope(|scope| {
        let workers = set
            .ids()
            .map(|id| {
                let hidden = &hidden;
                scope.spawn(move || {
                    let name = set.name(id).unwrap_or("repository");
                    let repository = set
                        .repository(id)
                        .ok_or_else(|| format!("unknown repository {name}"))?;
                    let head = super::resolve_revision(repository, revision)
                        .map_err(|error| format!("{name}: {error}"))?;
                    let walked = walk::commits(repository, head, hidden, options)
                        .map_err(|error| format!("{name}: {error}"))?;
                    Ok(History {
                        repository: id,
                        head,
                        commits: walked.records.into_iter().map(|record| record.id).collect(),
                        boundary: walked.boundary,
                    })
                })
            })
            .collect::<Vec<_>>();
        workers
            .into_iter()
            .map(|worker| {
                worker
                    .join()
                    .map_err(|_| "repository history worker panicked".to_owned())?
            })
            .collect()
    })
}

fn shared_commits(
    set: &RepositorySet,
    revision: &str,
    options: HistoryOptions,
) -> Result<Value, String> {
    let histories = histories(set, revision, options)?;
    let truncated = histories
        .iter()
        .filter(|history| history.boundary)
        .filter_map(|history| set.name(history.repository))
        .collect::<Vec<_>>();
    let mut owners = BTreeMap::<ObjectId, BTreeSet<RepositoryId>>::new();
    for history in &histories {
        for id in &history.commits {
            owners.entry(*id).or_default().insert(history.repository);
        }
    }
    Ok(json!({
        "status": "COMPLETE",
        "git_evidence": {"present": true},
        "action": "shared_commits",
        "revision": revision,
        "history_truncated": !truncated.is_empty(),
        "truncated_repositories": truncated,
        "commits": owners.into_iter().filter(|(_, owners)| owners.len() > 1).map(|(id, owners)| json!({
            "id": id.to_string(),
            "repositories": owners.into_iter()
                .filter_map(|owner| set.name(owner)).collect::<Vec<_>>()
        })).collect::<Vec<_>>()
    }))
}

/// `left` at the base against `right` at the head. `base_ref` (or
/// `revision`) may be written `A..B` when `head_ref` is not given.
fn diff(set: &RepositorySet, args: &Value, revision: &str) -> Result<Value, String> {
    let left = arg_str(args, "left")?;
    let right = arg_str(args, "right")?;
    let left_id = set
        .id(left)
        .ok_or_else(|| format!("repository is not registered: {left}"))?;
    let right_id = set
        .id(right)
        .ok_or_else(|| format!("repository is not registered: {right}"))?;
    let (base, head) = super::base_head(
        optional_str(args, "base_ref")?.unwrap_or(revision),
        optional_str(args, "head_ref")?,
        "head_ref",
    )?;
    let head = head.unwrap_or_else(|| revision.to_owned());
    let resolve = |id: RepositoryId, name: &str, spec: &str| {
        set.repository(id)
            .ok_or_else(|| format!("unknown repository {name}"))
            .and_then(|repository| super::resolve_revision(repository, spec))
            .map_err(|error| format!("{name}: {error}"))
    };
    let base_commit = resolve(left_id, left, &base)?;
    let head_commit = resolve(right_id, right, &head)?;
    let changes = set
        .diff_commits(
            left_id,
            &base_commit.to_string(),
            right_id,
            &head_commit.to_string(),
        )
        .map_err(|error| error.to_string())?;
    Ok(json!({
        "status": "COMPLETE",
        "git_evidence": {"present": true},
        "action": "diff",
        "left": {"repository": left, "revision": base, "commit": base_commit.to_string()},
        "right": {"repository": right, "revision": head, "commit": head_commit.to_string()},
        "changes": changes.into_iter().map(change_json).collect::<Vec<_>>()
    }))
}

fn change_json(change: weavatrix_git::TreeChange) -> Value {
    json!({
        "path": String::from_utf8_lossy(&change.path),
        "kind": format!("{:?}", change.kind).to_ascii_lowercase(),
        "old": change.old.map(|entry| entry.id.to_string()),
        "new": change.new.map(|entry| entry.id.to_string())
    })
}
