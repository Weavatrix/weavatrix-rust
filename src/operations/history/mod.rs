use crate::engine::RepositoryState;
#[cfg(feature = "git")]
use crate::operations::{optional_bool, optional_str, optional_u64};

mod fetch;
mod rev;

use blazingly_json::Value;
#[cfg(feature = "git")]
use blazingly_json::json;
pub(in crate::operations) use fetch::fetch;
#[cfg(feature = "git")]
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(feature = "git")]
use weavatrix_git::{HistoryOptions, Repository};

#[cfg(feature = "git")]
mod analytics;
#[cfg(feature = "git")]
mod blob;
#[cfg(feature = "git")]
mod cross_repo;
#[cfg(feature = "git")]
pub(in crate::operations) mod diff;
#[cfg(feature = "git")]
pub(in crate::operations) mod revision;
#[cfg(feature = "git")]
mod walk;

#[cfg(feature = "git")]
pub(in crate::operations) use blob::read_blob;
#[cfg(feature = "git")]
pub use cross_repo::cross_repo;

#[cfg(not(feature = "git"))]
pub(in crate::operations) fn read_blob(
    _state: &RepositoryState,
    _args: &Value,
) -> Result<Value, String> {
    Err("git capability is not compiled".to_owned())
}

#[cfg(feature = "git")]
pub fn history(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    let repository = Repository::open(state.root()).map_err(|error| error.to_string())?;
    let rev::Start { tip, hidden, range } = rev::start(
        &repository,
        optional_str(args, "revision")?.unwrap_or("HEAD"),
    )?;
    let max = usize::try_from(optional_u64(args, "max_commits")?.unwrap_or(100))
        .map_err(|_| "max_commits is too large")?;
    let months_arg = optional_u64(args, "months")?;
    let path = optional_str(args, "path")?.map(normalize_history_path);
    // A file history must reach the commit that last touched the file. The
    // six-month default is for repository-wide history only.
    let months = if path.is_some() && months_arg.is_none() {
        None
    } else {
        Some(months_arg.unwrap_or(6))
    };
    let since = months.map(|months| {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or(Duration::ZERO)
            .as_secs();
        let window = months.saturating_mul(2_629_746);
        i64::try_from(now.saturating_sub(window)).unwrap_or(i64::MIN)
    });
    let first_parent = optional_bool(args, "first_parent")?.unwrap_or(false);
    let (records, scanned, truncated) = if let Some(path) = path.as_deref() {
        file_history(&repository, tip, &hidden, path, max, since, first_parent)?
    } else {
        let walked = walk::commits(
            &repository,
            tip,
            &hidden,
            HistoryOptions {
                max_commits: max,
                since,
                first_parent,
                ..HistoryOptions::default()
            },
        )?;
        let scanned = walked.records.len();
        (walked.records, scanned, walked.boundary)
    };
    let budget = crate::operations::token_budget::requested(args)?;
    // Hotspots and co-change cost one `diff_commits` per commit and are the
    // bulk of the answer. A caller reading recent history is not asking for
    // them, so they are computed when asked for rather than by default.
    let mut report = if optional_bool(args, "include_analytics")?.unwrap_or(false) {
        json!({
            "status": "COMPLETE",
            "git_evidence": {"present": true},
            "revision": tip.to_string(),
            "history_scope": if path.is_some() { "path" } else { "repository" },
            "path": path,
            "months": months,
            "commits_scanned": scanned,
            "history_truncated": truncated,
            "analytics": analytics::analyze(state, &repository, &records, args)?
        })
    } else {
        json!({
            "status": "COMPLETE",
            "git_evidence": {"present": true, "changed_paths": false},
            "revision": tip.to_string(),
            "history_scope": if path.is_some() { "path" } else { "repository" },
            "path": path,
            "months": months,
            "commits_scanned": scanned,
            "history_truncated": truncated,
            "commits": analytics::commits(&records),
            "analytics": {
                "present": false,
                "reason": "hotspots and co-change diff every commit; pass include_analytics for them"
            }
        })
    };
    if let (Some(range), Some(object)) = (range, report.as_object_mut()) {
        object.insert("range".to_owned(), range);
    }
    crate::operations::token_budget::fit(
        &mut report,
        budget,
        &[
            "/analytics/cochange_pairs",
            "/analytics/commits",
            "/analytics/hotspots",
            "/commits",
        ],
    );
    Ok(report)
}

#[cfg(feature = "git")]
fn normalize_history_path(path: &str) -> String {
    path.trim().trim_start_matches("./").replace('\\', "/")
}

#[cfg(feature = "git")]
fn file_history(
    repository: &Repository,
    start: weavatrix_git::ObjectId,
    hidden: &std::collections::HashSet<weavatrix_git::ObjectId>,
    path: &str,
    max: usize,
    since: Option<i64>,
    first_parent: bool,
) -> Result<(Vec<weavatrix_git::HistoryRecord>, usize, bool), String> {
    // Walk a wider window than `max`, then keep the commits that touch `path`.
    // Filtering only the first `max` repository commits hides a file whose
    // latest edit is older than that page.
    let scan_cap = max.saturating_mul(40).clamp(max, 2_000);
    let walked = walk::commits(
        repository,
        start,
        hidden,
        HistoryOptions {
            max_commits: scan_cap,
            since,
            first_parent,
            ..HistoryOptions::default()
        },
    )?;
    let scanned = walked.records.len();
    let truncated = scanned == scan_cap || walked.boundary;
    let mut matched = Vec::new();
    for record in walked.records {
        if commit_touches(repository, &record, path)? {
            matched.push(record);
            if matched.len() == max {
                break;
            }
        }
    }
    let short = truncated && matched.len() < max;
    Ok((matched, scanned, short))
}

#[cfg(feature = "git")]
fn commit_touches(
    repository: &Repository,
    record: &weavatrix_git::HistoryRecord,
    wanted: &str,
) -> Result<bool, String> {
    let Some(parent) = record.commit.parents.first().copied() else {
        return path_in_tree(repository, record.commit.tree, wanted);
    };
    if !repository.contains(parent) {
        return Ok(false);
    }
    let changes = repository
        .diff_commits(parent, record.id)
        .map_err(|error| error.to_string())?;
    Ok(changes.into_iter().any(|change| {
        let path = String::from_utf8_lossy(&change.path).replace('\\', "/");
        path == wanted || path.starts_with(&format!("{wanted}/"))
    }))
}

#[cfg(feature = "git")]
fn path_in_tree(
    repository: &Repository,
    tree: weavatrix_git::ObjectId,
    wanted: &str,
) -> Result<bool, String> {
    let entries = repository
        .tree_manifest(tree)
        .map_err(|error| error.to_string())?;
    Ok(entries.into_iter().any(|entry| {
        let path = String::from_utf8_lossy(&entry.path).replace('\\', "/");
        path == wanted || path.starts_with(&format!("{wanted}/"))
    }))
}

#[cfg(not(feature = "git"))]
pub fn cross_repo(_state: &RepositoryState, _args: &Value) -> Result<Value, String> {
    Err("git capability is not compiled".to_owned())
}

#[cfg(not(feature = "git"))]
pub fn history(_state: &RepositoryState, _args: &Value) -> Result<Value, String> {
    Err("git capability is not compiled".to_owned())
}

#[cfg(feature = "git")]
pub fn changes(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    let repository = Repository::open(state.root()).map_err(|error| error.to_string())?;
    let head = resolve_revision(
        &repository,
        optional_str(args, "head_ref")?.unwrap_or("HEAD"),
    )?;
    let base_ref = optional_str(args, "base_ref")?;
    let base_alias = optional_str(args, "base")?;
    let base = if let Some(value) = base_ref.or(base_alias) {
        resolve_revision(&repository, value)?
    } else {
        first_parent(&repository, head)?
    };
    let changes = repository
        .diff_commits(base, head)
        .map_err(|error| error.to_string())?;
    Ok(json!({
        "status": "COMPLETE",
        "git_evidence": {"present": true},
        "base": base.to_string(),
        "head": head.to_string(),
        "changes": changes.into_iter().map(|change| json!({
            "path": String::from_utf8_lossy(&change.path),
            "kind": format!("{:?}", change.kind).to_ascii_lowercase(),
            "old": change.old.map(|entry| entry.id.to_string()),
            "new": change.new.map(|entry| entry.id.to_string())
        })).collect::<Vec<_>>()
    }))
}

#[cfg(not(feature = "git"))]
pub fn changes(_state: &RepositoryState, _args: &Value) -> Result<Value, String> {
    Err("git capability is not compiled".to_owned())
}

#[cfg(feature = "git")]
pub fn graph_diff(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    diff::graph_diff(state, args)
}

#[cfg(not(feature = "git"))]
pub fn graph_diff(_state: &RepositoryState, _args: &Value) -> Result<Value, String> {
    Err("git capability is not compiled".to_owned())
}

#[cfg(feature = "git")]
pub(super) fn worktree_changed_files(
    state: &RepositoryState,
    base_ref: &str,
) -> Result<Vec<String>, String> {
    revision::worktree_changed_files(state, base_ref)
}

#[cfg(feature = "git")]
pub(super) use revision::revision_evidence;

pub(in crate::operations) use rev::expand_range_args;

#[cfg(not(feature = "git"))]
pub(super) fn worktree_changed_files(
    _state: &RepositoryState,
    _base_ref: &str,
) -> Result<Vec<String>, String> {
    Err("git capability is not compiled".to_owned())
}

#[cfg(feature = "git")]
pub(in crate::operations) use rev::{base_head, first_parent, resolve_object, resolve_revision};
