//! Directories that only Git's machine-local exclusions keep out of a scan.
//!
//! The scan honours `.git/info/exclude` and the global `core.excludesFile` as
//! Git does. Neither file is part of the repository, so a reader of the
//! repository cannot see why such a directory is missing; this probe names
//! the directories beside the walked tree that only those files exclude.

use super::scan_policy::excluded_directory;
use std::collections::BTreeSet;
use std::path::Path;
use weavatrix_scan::{IgnorePolicy, RepositoryMatch, RepositoryMatcher, ScanOptions};

/// The repository's own ignore files (`.gitignore`, `.ignore`), without the
/// policy overrides and without Git's local exclusions.
pub(super) fn repository_matcher(root: &Path, options: &ScanOptions) -> Option<RepositoryMatcher> {
    let mut options = options.clone();
    options.override_rules.clear();
    options.ignore_policy.git_exclude = false;
    options.ignore_policy.git_global = false;
    options.ignore_policy.explicit_files.clear();
    RepositoryMatcher::with_options(root, &options).ok()
}

/// One local exclusion source alone: `info/exclude` (with a linked
/// worktree's shared file) or the global excludes file. `None` when the scan
/// does not read it or it holds no rule.
fn local_matcher(root: &Path, options: &ScanOptions, info: bool) -> Option<RepositoryMatcher> {
    let enabled = if info {
        options.ignore_policy.git_exclude
    } else {
        options.ignore_policy.git_global
    };
    if !enabled {
        return None;
    }
    let mut options = options.clone();
    options.override_rules.clear();
    let explicit = if info {
        std::mem::take(&mut options.ignore_policy.explicit_files)
    } else {
        Vec::new()
    };
    options.ignore_policy = IgnorePolicy::none()
        .with_git_exclude(info)
        .with_git_global(!info);
    options.ignore_policy.explicit_files = explicit;
    let matcher = RepositoryMatcher::with_options(root, &options).ok()?;
    (!matcher.sources().is_empty()).then_some(matcher)
}

pub(super) fn ignores(matcher: &mut Option<RepositoryMatcher>, absolute: &Path) -> bool {
    matcher.as_mut().is_some_and(|matcher| {
        matcher.matched(absolute, true).ok() == Some(RepositoryMatch::Ignore)
    })
}

/// Children of walked directories that Git's local exclusions remove and the
/// repository's own ignore files do not, as `(path, reason)`. Directories the
/// shared policy prunes are reported by the policy probe instead.
pub(super) fn excluded_directories(
    root: &Path,
    walked: &BTreeSet<String>,
    options: &ScanOptions,
    repository: &mut Option<RepositoryMatcher>,
) -> Vec<(String, &'static str)> {
    let mut info = local_matcher(root, options, true);
    let mut global = local_matcher(root, options, false);
    if info.is_none() && global.is_none() {
        return Vec::new();
    }
    let mut found = Vec::new();
    for directory in walked {
        let Ok(entries) = std::fs::read_dir(root.join(directory)) else {
            continue;
        };
        let mut children = entries
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .filter_map(|entry| entry.file_name().to_str().map(str::to_owned))
            .collect::<Vec<_>>();
        children.sort();
        for name in children {
            let relative = if directory.is_empty() {
                name
            } else {
                format!("{directory}/{name}")
            };
            if walked.contains(&relative) || excluded_directory(&relative).is_some() {
                continue;
            }
            let absolute = root.join(&relative);
            let reason = if ignores(&mut info, &absolute) {
                "git_info_exclude"
            } else if ignores(&mut global, &absolute) {
                "git_global_excludes"
            } else {
                continue;
            };
            if !ignores(repository, &absolute) {
                found.push((relative, reason));
            }
        }
    }
    found
}
