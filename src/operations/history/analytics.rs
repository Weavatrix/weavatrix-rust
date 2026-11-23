use crate::engine::RepositoryState;
use crate::operations::optional_u64;
use blazingly_json::{Value, json};
use std::collections::BTreeMap;
use weavatrix_git::{HistoryRecord, Repository};
use weavatrix_graph::{NodeIndex, NodeKind};

/// The commit log alone: identity, time and summary, with no diff.
///
/// Hotspots and co-change need one `diff_commits` per commit and dominate both
/// the answer and its latency. A caller asking what changed recently is asking
/// for this, and paying for the analysis it did not ask for is the difference
/// between an answer that costs a few hundred tokens and one that costs
/// several thousand.
pub(super) fn commits(records: &[HistoryRecord]) -> Vec<Value> {
    records
        .iter()
        .map(|record| {
            json!({
                "id": record.id.to_string(),
                "time": commit_time(record),
                "summary": record.commit.summary_lossy()
            })
        })
        .collect()
}

fn commit_time(record: &HistoryRecord) -> Option<i64> {
    record
        .commit
        .committer
        .as_ref()
        .or(record.commit.author.as_ref())
        .map(|signature| signature.timestamp)
}

#[derive(Default)]
struct Tally {
    frequency: BTreeMap<String, u64>,
    coupling: BTreeMap<(String, String), u64>,
    commits: Vec<Value>,
    /// Commits whose first parent is beyond a shallow boundary.
    unknown: usize,
}

fn tally(repository: &Repository, records: &[HistoryRecord]) -> Result<Tally, String> {
    let mut tally = Tally::default();
    for record in records {
        let Some(mut paths) = changed_paths(repository, record)? else {
            tally.unknown += 1;
            tally.commits.push(json!({
                "id": record.id.to_string(),
                "time": commit_time(record),
                "changed_files": null,
                "parent_missing": true,
                "summary": record.commit.summary_lossy()
            }));
            continue;
        };
        paths.sort_unstable();
        paths.dedup();
        for path in &paths {
            *tally.frequency.entry(path.clone()).or_default() += 1;
        }
        for (offset, left) in paths.iter().take(250).enumerate() {
            for right in paths.iter().take(250).skip(offset + 1) {
                *tally
                    .coupling
                    .entry((left.clone(), right.clone()))
                    .or_default() += 1;
            }
        }
        tally.commits.push(json!({
            "id": record.id.to_string(),
            "time": commit_time(record),
            "changed_files": paths.len(),
            "summary": record.commit.summary_lossy()
        }));
    }
    Ok(tally)
}

pub(super) fn analyze(
    state: &RepositoryState,
    repository: &Repository,
    records: &[HistoryRecord],
    args: &Value,
) -> Result<Value, String> {
    let Tally {
        frequency,
        coupling,
        commits,
        unknown,
    } = tally(repository, records)?;
    let mut hotspots = frequency
        .into_iter()
        .map(|(path, changes)| {
            let degree = file_degree(state, &path);
            (
                changes.saturating_mul(u64::try_from(degree).unwrap_or(u64::MAX) + 1),
                path,
                changes,
                degree,
            )
        })
        .collect::<Vec<_>>();
    hotspots
        .sort_unstable_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
    let top = usize::try_from(optional_u64(args, "top_n")?.unwrap_or(10))
        .map_err(|_| "top_n is too large".to_owned())?;
    let minimum = optional_u64(args, "min_pair_count")?.unwrap_or(3);
    let max_pairs = usize::try_from(optional_u64(args, "max_pairs")?.unwrap_or(100))
        .map_err(|_| "max_pairs is too large".to_owned())?;
    let mut pairs = coupling
        .into_iter()
        .filter(|(_, count)| *count >= minimum)
        .collect::<Vec<_>>();
    pairs.sort_unstable_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
    let mut report = json!({
        "status": "COMPLETE",
        "commits_scanned": records.len(),
        "commits": commits,
        "hotspots": hotspots.into_iter().take(top).map(
            |(score, path, changes, graph_degree)| json!({
                "path": path,
                "change_frequency": changes,
                "graph_degree": graph_degree,
                "score": score
            })
        ).collect::<Vec<_>>(),
        "cochange_pairs": pairs.into_iter().take(max_pairs).map(
            |((left, right), count)| json!({
                "left": left,
                "right": right,
                "commits": count
            })
        ).collect::<Vec<_>>(),
        "metric": "changed-file frequency multiplied by static graph connectivity",
        "git_evidence": {
            "present": true,
            "changed_paths": true,
            "commit_messages": true
        },
        "numstat_lines": {
            "present": false,
            "reason": "this history contract analyzes changed paths and graph connectivity; it does not request line-addition and line-deletion counts"
        }
    });
    if unknown > 0
        && let Some(object) = report.as_object_mut()
    {
        object.insert(
            "shallow_boundary".to_owned(),
            json!({
                "commits_without_parent": unknown,
                "note": "these commits' parents are not in this shallow clone, so their changed files are unknown and left out of hotspots and co-change"
            }),
        );
    }
    Ok(report)
}

/// The paths a commit changed against its first parent. A root commit adds
/// every file in its tree, as `git log --name-only` lists them. `None` when
/// the parent is beyond a shallow boundary: its changes cannot be known.
fn changed_paths(
    repository: &Repository,
    record: &HistoryRecord,
) -> Result<Option<Vec<String>>, String> {
    let normalize = |path: &[u8]| String::from_utf8_lossy(path).replace('\\', "/");
    let Some(parent) = record.commit.parents.first().copied() else {
        return repository
            .tree_manifest(record.commit.tree)
            .map_err(|error| error.to_string())
            .map(|entries| Some(entries.iter().map(|entry| normalize(&entry.path)).collect()));
    };
    if !repository.contains(parent) {
        return Ok(None);
    }
    repository
        .diff_commits(parent, record.id)
        .map_err(|error| error.to_string())
        .map(|changes| {
            Some(
                changes
                    .iter()
                    .map(|change| normalize(&change.path))
                    .collect(),
            )
        })
}

fn file_degree(state: &RepositoryState, path: &str) -> usize {
    state
        .graph()
        .nodes()
        .iter()
        .enumerate()
        .find(|(_, node)| node.kind == NodeKind::File && node.label == path)
        .map_or(0, |(slot, _)| {
            let index = NodeIndex::new(u32::try_from(slot).unwrap_or(u32::MAX));
            state
                .graph()
                .in_degree(index)
                .unwrap_or(0)
                .saturating_add(state.graph().out_degree(index).unwrap_or(0))
        })
}
