use crate::engine::RepositoryState;
use crate::operations::{arg_str, optional_bool, optional_str, optional_u64};
use blazingly_json::{Value, json};
use weavatrix_git::{HistoryOptions, RepositorySet};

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
            let histories = set
                .histories_from_parallel(revision, options)
                .map_err(|error| error.to_string())?;
            Ok(json!({
                "status": "COMPLETE",
                "git_evidence": {"present": true},
                "action": "histories",
                "revision": revision,
                "repositories": histories.into_iter().map(|history| json!({
                    "name": set.name(history.repository),
                    "head": history.head.to_string(),
                    "commits": history.commits.into_iter()
                        .map(|id| id.to_string()).collect::<Vec<_>>()
                })).collect::<Vec<_>>()
            }))
        }
        "shared_commits" => {
            let shared = set
                .shared_commits_from(revision, options)
                .map_err(|error| error.to_string())?;
            Ok(json!({
                "status": "COMPLETE",
                "git_evidence": {"present": true},
                "action": "shared_commits",
                "revision": revision,
                "commits": shared.into_iter().map(|commit| json!({
                    "id": commit.id.to_string(),
                    "repositories": commit.repositories.into_iter()
                        .filter_map(|id| set.name(id)).collect::<Vec<_>>()
                })).collect::<Vec<_>>()
            }))
        }
        "diff" => {
            let left = arg_str(args, "left")?;
            let right = arg_str(args, "right")?;
            let left_id = set
                .id(left)
                .ok_or_else(|| format!("repository is not registered: {left}"))?;
            let right_id = set
                .id(right)
                .ok_or_else(|| format!("repository is not registered: {right}"))?;
            let base = optional_str(args, "base_ref")?.unwrap_or(revision);
            let head = optional_str(args, "head_ref")?.unwrap_or(revision);
            let changes = set
                .diff_commits(left_id, base, right_id, head)
                .map_err(|error| error.to_string())?;
            Ok(json!({
                "status": "COMPLETE",
                "git_evidence": {"present": true},
                "action": "diff",
                "left": {"repository": left, "revision": base},
                "right": {"repository": right, "revision": head},
                "changes": changes.into_iter().map(change_json).collect::<Vec<_>>()
            }))
        }
        action => Err(format!(
            "cross_repo_git action {action:?} is invalid; expected histories, shared_commits, or diff"
        )),
    }
}

fn change_json(change: weavatrix_git::TreeChange) -> Value {
    json!({
        "path": String::from_utf8_lossy(&change.path),
        "kind": format!("{:?}", change.kind).to_ascii_lowercase(),
        "old": change.old.map(|entry| entry.id.to_string()),
        "new": change.new.map(|entry| entry.id.to_string())
    })
}
