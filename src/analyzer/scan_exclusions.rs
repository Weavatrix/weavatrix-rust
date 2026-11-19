//! Bounded evidence of what the shared directory policy keeps out of a scan.
//!
//! The scanner prunes a policy directory without reading it, so a scan
//! report cannot say what it skipped. This probe looks for policy-named
//! directories beside the directories the scan did walk, drops the ones Git
//! already ignores (ignore files, `.git/info/exclude`, the global excludes
//! file), and counts the files in each that the analyzer would otherwise read.
//! Names are compared exactly, as the scanner's rules are: on a
//! case-insensitive file system `Build/` is read, so it is not listed.

use super::scan_policy::{AGENT_WORKTREES, ANY_DEPTH, ROOT_ONLY, directory_reason};
use std::collections::BTreeSet;
use std::path::Path;
use weavatrix_scan::{RepositoryMatch, RepositoryMatcher, ScanOptions};

const MAX_LISTED: usize = 20;
const MAX_PROBED_DIRECTORIES: usize = 20_000;
const MAX_ENTRIES_PER_DIRECTORY: usize = 5_000;

/// One excluded directory that holds files the analyzer reads elsewhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExcludedDirectory {
    pub(crate) path: String,
    pub(crate) reason: &'static str,
    pub(crate) candidate_files: usize,
    /// The count stopped at the per-directory entry bound.
    pub(crate) truncated: bool,
}

/// Directories the policy removed that Git does not ignore itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ScanExclusions {
    pub(crate) directories: Vec<ExcludedDirectory>,
    /// More directories may qualify than are listed, or the probe hit a bound.
    pub(crate) truncated: bool,
}

pub(super) fn probe(
    root: &Path,
    scanned: impl Iterator<Item = String>,
    selects: &dyn Fn(&str) -> bool,
    options: &ScanOptions,
) -> ScanExclusions {
    let (walked, mut truncated) = walked_directories(scanned);
    let mut candidates = present(root, &walked.into_iter().collect::<Vec<_>>());
    candidates.sort();
    let mut matcher = None::<Option<RepositoryMatcher>>;
    let mut found = Vec::new();
    for (directory, name) in candidates {
        if found.len() == MAX_LISTED {
            truncated = true;
            break;
        }
        if !exactly_named(&root.join(&directory), name) {
            continue;
        }
        let at_root = directory.is_empty();
        let relative = join(&directory, name);
        let absolute = root.join(&relative);
        let ignored = matcher
            .get_or_insert_with(|| git_matcher(root, options))
            .as_mut()
            .is_some_and(|matcher| {
                matcher.matched(&absolute, true).ok() == Some(RepositoryMatch::Ignore)
            });
        if ignored {
            continue;
        }
        let (candidate_files, capped) = count_candidates(&absolute, &relative, selects);
        if candidate_files > 0 {
            found.push(ExcludedDirectory {
                reason: reason(&relative, at_root),
                path: relative,
                candidate_files,
                truncated: capped,
            });
        }
    }
    ScanExclusions {
        directories: found,
        truncated,
    }
}

fn walked_directories(scanned: impl Iterator<Item = String>) -> (BTreeSet<String>, bool) {
    let mut directories = BTreeSet::from([String::new()]);
    let mut truncated = false;
    for file in scanned {
        let mut current = file.replace('\\', "/");
        while let Some((parent, _)) = current.rsplit_once('/') {
            if !directories.insert(parent.to_owned()) {
                break;
            }
            current = parent.to_owned();
        }
        if directories.len() >= MAX_PROBED_DIRECTORIES {
            truncated = true;
            break;
        }
    }
    (directories, truncated)
}

/// Policy-named directories that exist beside the walked ones, as
/// `(walked directory, name)`: one metadata call per name and directory, on
/// a few threads once the tree is large enough to pay for them.
fn present(root: &Path, walked: &[String]) -> Vec<(String, &'static str)> {
    let hits = |directories: &[String]| {
        let mut hits = Vec::new();
        for directory in directories {
            for name in probed_names(directory.is_empty()) {
                if std::fs::symlink_metadata(root.join(join(directory, name)))
                    .is_ok_and(|metadata| metadata.is_dir())
                {
                    hits.push((directory.clone(), name));
                }
            }
        }
        hits
    };
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .clamp(1, 8);
    if walked.len() < 512 || workers == 1 {
        return hits(walked);
    }
    let chunk = walked.len().div_ceil(workers);
    std::thread::scope(|scope| {
        let handles = walked
            .chunks(chunk)
            .map(|directories| scope.spawn(move || hits(directories)))
            .collect::<Vec<_>>();
        handles
            .into_iter()
            .flat_map(|handle| handle.join().unwrap_or_default())
            .collect()
    })
}

/// Policy names worth probing: VCS metadata never holds source files.
fn probed_names(at_root: bool) -> impl Iterator<Item = &'static str> {
    let nested = ANY_DEPTH
        .iter()
        .copied()
        .filter(|name| !matches!(*name, ".git" | ".hg" | ".svn"))
        .chain(AGENT_WORKTREES.iter().copied());
    let root = ROOT_ONLY.iter().copied().filter(move |_| at_root);
    nested.chain(root)
}

/// Whether each segment of `name` exists under `directory` with exactly this
/// spelling, as the scanner's case-sensitive rules require.
fn exactly_named(directory: &Path, name: &str) -> bool {
    let mut directory = directory.to_path_buf();
    for segment in name.split('/') {
        let listed = std::fs::read_dir(&directory).is_ok_and(|mut entries| {
            entries.any(|entry| entry.is_ok_and(|entry| entry.file_name() == segment))
        });
        if !listed {
            return false;
        }
        directory.push(segment);
    }
    true
}

fn reason(relative: &str, at_root: bool) -> &'static str {
    if relative.ends_with(AGENT_WORKTREES[1]) {
        return "agent_worktree";
    }
    let name = relative.rsplit('/').next().unwrap_or(relative);
    directory_reason(name, at_root).unwrap_or("policy")
}

/// Git's own ignore sources, without the policy overrides: those would
/// report every probed directory as ignored.
fn git_matcher(root: &Path, options: &ScanOptions) -> Option<RepositoryMatcher> {
    let mut options = options.clone();
    options.override_rules.clear();
    options.ignore_policy = options
        .ignore_policy
        .clone()
        .with_git_exclude(true)
        .with_git_global(true);
    RepositoryMatcher::with_options(root, &options).ok()
}

fn count_candidates(
    absolute: &Path,
    relative: &str,
    selects: &dyn Fn(&str) -> bool,
) -> (usize, bool) {
    let mut pending = vec![(absolute.to_path_buf(), relative.to_owned())];
    let mut visited = 0_usize;
    let mut files = 0_usize;
    while let Some((directory, prefix)) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            visited += 1;
            if visited > MAX_ENTRIES_PER_DIRECTORY {
                return (files, true);
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = join(&prefix, &name);
            if kind.is_dir() {
                pending.push((entry.path(), path));
            } else if kind.is_file() && selects(&path) {
                files += 1;
            }
        }
    }
    (files, false)
}

fn join(directory: &str, name: &str) -> String {
    if directory.is_empty() {
        name.to_owned()
    } else {
        format!("{directory}/{name}")
    }
}
