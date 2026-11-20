//! Worktree changes against a revision, decided the way `git diff <base>` does.
//!
//! Both sides use the scanner's directory policy: the baseline keeps only
//! blobs a worktree scan could read, so a tracked file inside a policy
//! directory is not a phantom removal, and a tracked file the scan skipped
//! while it is still on disk (ignored since, oversized) is compared like any
//! other. A file whose index entry still describes it is unchanged without a
//! read; any other file is read and compared after Git's line-ending
//! conversion.

use super::eol::Eol;
use crate::analyzer::Analyzer;
use crate::engine::RepositoryState;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::time::UNIX_EPOCH;
use weavatrix_git::{EntryKind, IndexEntry, ObjectId, ObjectKind, Repository};
use weavatrix_graph::{Graph, NodeKind};

/// Supported-source blobs of `revision`, filtered like a worktree scan.
fn baseline_blobs(
    analyzer: &Analyzer,
    repository: &Repository,
    revision: ObjectId,
) -> Result<BTreeMap<String, ObjectId>, String> {
    let snapshot = repository
        .snapshot(&revision.to_string())
        .map_err(|error| error.to_string())?;
    let mut baseline = BTreeMap::new();
    for entry in snapshot.entries {
        if entry.kind != EntryKind::Blob {
            continue;
        }
        let path = std::str::from_utf8(&entry.path)
            .map_err(|_| "Git revision contains a non-UTF-8 source path")?
            .replace('\\', "/");
        if analyzer.selects_path(&path) {
            baseline.insert(path, entry.id);
        }
    }
    Ok(baseline)
}

/// Exact supported-source changes between `base` and the analyzed worktree.
pub(super) fn changed_files(
    state: &RepositoryState,
    repository: &Repository,
    base: ObjectId,
) -> Result<Vec<String>, String> {
    let analyzer = Analyzer::default();
    let mut baseline = baseline_blobs(&analyzer, repository, base)?;
    let mut compare = Compare {
        repository,
        index: Stat::load(repository),
        eol: Eol::load(state.root(), repository),
    };
    let mut changed = BTreeSet::new();
    for file in &state.scan_report().files {
        let path = file.relative.replace('\\', "/");
        if !analyzer.selects_path(&path) {
            continue;
        }
        let Some(id) = baseline.remove(&path) else {
            changed.insert(path);
            continue;
        };
        if compare.differs(&path, id, &file.absolute)? {
            changed.insert(path);
        }
    }
    // A tracked path the scan did not read (ignored since, or oversized) is
    // still what `git diff` compares: removed when it is gone, changed when
    // its bytes are, and no change otherwise.
    for (path, id) in baseline {
        let absolute = state.root().join(&path);
        let present = std::fs::symlink_metadata(&absolute).is_ok_and(|metadata| metadata.is_file());
        if !present || compare.differs(&path, id, &absolute)? {
            changed.insert(path);
        }
    }
    Ok(changed.into_iter().collect())
}

/// One worktree file against its baseline blob, the way `git diff` decides.
struct Compare<'a> {
    repository: &'a Repository,
    index: Stat,
    eol: Eol,
}

impl Compare<'_> {
    fn differs(&mut self, path: &str, id: ObjectId, absolute: &Path) -> Result<bool, String> {
        if self.index.conflicted.contains(path) {
            return Ok(true);
        }
        if self.index.proves_unchanged(path, id, absolute) {
            return Ok(false);
        }
        let blob = blob(self.repository, id, path)?;
        let actual =
            std::fs::read(absolute).map_err(|error| format!("cannot read {path}: {error}"))?;
        Ok(!self.eol.equivalent(path, &actual, &blob))
    }
}

/// Candidate files that are unchanged for Git although their scanned size
/// differs from the baseline: a CRLF checkout of an LF blob.
fn line_ending_only(
    state: &RepositoryState,
    repository: &Repository,
    baseline: &BTreeMap<String, ObjectId>,
    candidates: &BTreeSet<String>,
) -> Result<BTreeSet<String>, String> {
    let mut compare = Compare {
        repository,
        index: Stat::load(repository),
        eol: Eol::load(state.root(), repository),
    };
    let mut found = BTreeSet::new();
    for file in &state.scan_report().files {
        let path = file.relative.replace('\\', "/");
        let (true, Some(id)) = (candidates.contains(&path), baseline.get(&path)) else {
            continue;
        };
        if !compare.differs(&path, *id, &file.absolute)? {
            found.insert(path);
        }
    }
    Ok(found)
}

/// Worktree files Git holds unchanged although their graph nodes differ.
///
/// A CRLF checkout of an LF blob is unchanged for Git, but its file node
/// carries the CRLF size and its declarations CRLF source fingerprints. Only
/// files whose size moved are checked, and only those that `git diff` would
/// not report are returned.
pub(in crate::operations::history) fn resized_line_ending_only(
    state: &RepositoryState,
    repository: &Repository,
    analyzer: &Analyzer,
    base: ObjectId,
    baseline: &Graph,
) -> Result<BTreeSet<String>, String> {
    let resized = state
        .graph()
        .nodes()
        .iter()
        .filter(|node| node.kind == NodeKind::File)
        .filter(|node| {
            baseline.node(node.id.as_str()).is_some_and(|before| {
                before.attributes.get("bytes") != node.attributes.get("bytes")
            })
        })
        .map(|node| node.label.clone())
        .collect::<BTreeSet<_>>();
    if resized.is_empty() {
        return Ok(BTreeSet::new());
    }
    let blobs = baseline_blobs(analyzer, repository, base)?;
    line_ending_only(state, repository, &blobs, &resized)
}

fn blob(repository: &Repository, id: ObjectId, path: &str) -> Result<Vec<u8>, String> {
    let object = repository.object(id).map_err(|error| error.to_string())?;
    if object.kind != ObjectKind::Blob {
        return Err(format!("snapshot entry {path} is not a blob"));
    }
    Ok(object.data)
}

/// The index's stat cache, used the way Git uses it: an entry whose blob is
/// the baseline blob and whose size and mtime still match the file proves the
/// file unchanged, unless the file was written in the same second as the index.
struct Stat {
    entries: HashMap<String, IndexEntry>,
    conflicted: BTreeSet<String>,
    written: Option<u64>,
}

impl Stat {
    fn load(repository: &Repository) -> Self {
        let mut entries = HashMap::new();
        let mut conflicted = BTreeSet::new();
        if let Ok(index) = repository.index_shared() {
            for entry in index.entries() {
                let Ok(path) = std::str::from_utf8(&entry.path) else {
                    continue;
                };
                if entry.stage > 0 {
                    conflicted.insert(path.to_owned());
                } else {
                    entries.insert(path.to_owned(), entry.clone());
                }
            }
        }
        let written = std::fs::metadata(repository.git_dir().join("index"))
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|elapsed| elapsed.as_secs());
        Self {
            entries,
            conflicted,
            written,
        }
    }

    fn proves_unchanged(&self, path: &str, baseline: ObjectId, absolute: &Path) -> bool {
        let (Some(entry), Some(written)) = (self.entries.get(path), self.written) else {
            return false;
        };
        if entry.id != baseline || entry.skip_worktree || entry.intent_to_add {
            return false;
        }
        let Ok(metadata) = std::fs::symlink_metadata(absolute) else {
            return false;
        };
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|elapsed| elapsed.as_secs());
        // Git keeps the low 32 bits of size and seconds.
        let size_matches = u64::from(entry.size) == metadata.len() & u64::from(u32::MAX);
        let time_matches = modified
            .is_some_and(|seconds| u64::from(entry.mtime_seconds) == seconds & u64::from(u32::MAX));
        metadata.is_file()
            && size_matches
            && time_matches
            && u64::from(entry.mtime_seconds) < written & u64::from(u32::MAX)
    }
}
