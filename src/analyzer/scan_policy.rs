//! The one directory policy every repository walk shares.
//!
//! weavatrix-scan's standard skip list drops `build`, `dist` and `coverage` by
//! name at any depth, so a Rust module such as `src/operations/build/` vanished
//! from the graph, the search index and every tool without a warning. The
//! engine switches that list off and states its own policy: VCS metadata,
//! environments and package stores at any depth, generated output only
//! directly under the repository root, and agent worktree copies anywhere.
//! A nested `build/` that the repository ignores stays out through its own
//! ignore files, and Git's machine-local exclusions (`.git/info/exclude`,
//! `core.excludesFile`) apply at a work tree root as Git applies them.

use std::path::{Path, PathBuf};
use weavatrix_scan::{ScanOptions, StandardSkips};

/// Directory names skipped at any depth.
pub(crate) const ANY_DEPTH: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    ".venv",
    "__pycache__",
    "node_modules",
    "target",
    "vendor",
];

/// Directory names skipped only directly under the repository root.
pub(crate) const ROOT_ONLY: &[&str] = &["build", "coverage", "dist"];

/// Agent worktree checkouts: a copy of the repository, not a second product.
pub(crate) const AGENT_WORKTREES: &[&str] = &[".worktrees", ".claude/worktrees"];

/// Negations flip to `Ignore` in weavatrix-scan and do not set its
/// `has_includes`, so the rest of the tree stays selected. An override ignore
/// on a directory prunes it before the walker reads it.
const WORKTREE_RULES: &[&str] = &[
    "!.worktrees",
    "!.worktrees/**",
    "!**/.worktrees/**",
    "!.claude/worktrees",
    "!.claude/worktrees/**",
    "!**/.claude/worktrees/**",
];

/// Installs the shared policy on scanner options for a walk of `root`.
///
/// Callers add their own override rules first: a later rule wins in
/// weavatrix-scan, so the policy keeps a package store out even when a
/// caller's glob would match it.
pub(crate) fn apply(options: &mut ScanOptions, root: &Path) {
    options.standard_skips = StandardSkips::Disabled;
    options.override_rules.extend(override_rules());
    honour_git_excludes(options, root);
}

/// Git's machine-local exclusions, `.git/info/exclude` and the global
/// `core.excludesFile`, apply as Git applies them: their patterns are
/// anchored at the work tree root, so they are read only when `root` is one.
/// A linked worktree's `.git` is a file; Git reads `info/exclude` from the
/// common directory it names, so that file is added explicitly.
fn honour_git_excludes(options: &mut ScanOptions, root: &Path) {
    let dot_git = root.join(".git");
    if !dot_git.exists() {
        return;
    }
    options.ignore_policy.git_exclude = true;
    options.ignore_policy.git_global = true;
    if let Some(shared) = linked_worktree_exclude(root, &dot_git)
        && !options.ignore_policy.explicit_files.contains(&shared)
    {
        options.ignore_policy.explicit_files.push(shared);
    }
}

/// `info/exclude` of the common Git directory behind a linked worktree.
fn linked_worktree_exclude(root: &Path, dot_git: &Path) -> Option<PathBuf> {
    if !dot_git.is_file() {
        return None;
    }
    let pointer = std::fs::read_to_string(dot_git).ok()?;
    let private = root.join(pointer.trim().strip_prefix("gitdir:")?.trim());
    let common = std::fs::read_to_string(private.join("commondir")).ok()?;
    let exclude = private.join(common.trim()).join("info").join("exclude");
    exclude.is_file().then_some(exclude)
}

/// Nested directories named like root output that a scan still reads.
///
/// Scanners built on the standard skip list (weavatrix-search, weavatrix-clone)
/// prune these by name; a caller that must see the graph's files walks each
/// one as an extra root. The list is sorted and capped at 256 directories.
#[cfg_attr(not(feature = "search"), allow(dead_code))]
pub(crate) fn nested_output_directories<'a>(files: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut found = std::collections::BTreeSet::new();
    for file in files {
        let parts = segments(file);
        for depth in 1..parts.len().saturating_sub(1) {
            if ROOT_ONLY.contains(&parts[depth]) {
                found.insert(parts[..=depth].join("/"));
            }
        }
    }
    found.into_iter().take(256).collect()
}

/// Whether a `/`-separated repository file path lies under a nested
/// directory named like root output: one the graph reads and scanners built
/// on the standard skip list prune.
#[cfg_attr(not(feature = "clone"), allow(dead_code))]
pub(crate) fn under_nested_output(relative: &str) -> bool {
    let parts = segments(relative);
    parts
        .get(1..parts.len().saturating_sub(1))
        .is_some_and(|directories| directories.iter().any(|name| ROOT_ONLY.contains(name)))
}

pub(crate) fn override_rules() -> impl Iterator<Item = String> {
    // `!name/` has no slash before the name, so it matches a directory of
    // that name at any depth; `!/name/` is anchored to the scan root.
    ANY_DEPTH
        .iter()
        .map(|name| format!("!{name}/"))
        .chain(ROOT_ONLY.iter().map(|name| format!("!/{name}/")))
        .chain(WORKTREE_RULES.iter().map(|rule| (*rule).to_owned()))
}

/// Why the shared policy keeps a `/`-separated repository path out of every
/// walk, or `None` when no directory on the path is excluded.
///
/// This mirrors the override rules for paths that are not walked, such as
/// blobs of a Git revision or pairs another scanner produced.
#[cfg_attr(not(feature = "git"), allow(dead_code))]
pub(crate) fn excluded(relative: &str) -> Option<&'static str> {
    let segments = segments(relative);
    excluded_segments(&segments[..segments.len().saturating_sub(1)])
}

/// Why the shared policy prunes the directory at `relative`, if it does.
pub(crate) fn excluded_directory(relative: &str) -> Option<&'static str> {
    excluded_segments(&segments(relative))
}

fn segments(relative: &str) -> Vec<&str> {
    relative
        .trim_start_matches("./")
        .split(['/', '\\'])
        .filter(|segment| !segment.is_empty())
        .collect()
}

fn excluded_segments(directories: &[&str]) -> Option<&'static str> {
    for (index, segment) in directories.iter().enumerate() {
        if let Some(reason) = directory_reason(segment, index == 0) {
            return Some(reason);
        }
        if *segment == ".claude" && directories.get(index + 1) == Some(&"worktrees") {
            return Some("agent_worktree");
        }
    }
    None
}

/// Why a directory named `name` is excluded, with `at_root` true for a
/// direct child of the repository root.
pub(crate) fn directory_reason(name: &str, at_root: bool) -> Option<&'static str> {
    if name == ".worktrees" {
        return Some("agent_worktree");
    }
    if at_root && ROOT_ONLY.contains(&name) {
        return Some("root_output");
    }
    match name {
        ".git" | ".hg" | ".svn" => Some("vcs_metadata"),
        ".venv" | "__pycache__" => Some("environment"),
        "node_modules" | "vendor" => Some("package_store"),
        "target" => Some("build_output"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        excluded, excluded_directory, nested_output_directories, override_rules,
        under_nested_output,
    };

    #[test]
    fn nested_output_directories_are_each_listed_once() {
        let files = [
            "src/operations/build/mod.rs",
            "src/operations/build/model.rs",
            "a/dist/x/build/y.js",
            "build.rs",
            "src/lib.rs",
        ];
        assert_eq!(
            nested_output_directories(files.into_iter()),
            vec!["a/dist", "a/dist/x/build", "src/operations/build"]
        );
    }

    #[test]
    fn only_files_below_a_nested_output_name_are_under_one() {
        assert!(under_nested_output("src/build/b.js"));
        assert!(under_nested_output("a/dist/x/y.js"));
        assert!(!under_nested_output("build/out.js"));
        assert!(!under_nested_output("src/build.rs"));
        assert!(!under_nested_output("lib.rs"));
    }

    #[test]
    fn a_directory_path_is_judged_on_every_segment() {
        assert_eq!(excluded_directory("build"), Some("root_output"));
        assert_eq!(excluded_directory("src/build"), None);
        assert_eq!(excluded_directory("a/node_modules"), Some("package_store"));
        assert_eq!(
            excluded_directory(".claude/worktrees"),
            Some("agent_worktree")
        );
        assert_eq!(excluded_directory(".claude"), None);
    }

    #[test]
    fn nested_output_names_are_source_and_root_ones_are_not() {
        assert_eq!(excluded("src/operations/build/mod.rs"), None);
        assert_eq!(excluded("tests/analyze_more/build/p2.rs"), None);
        assert_eq!(excluded("packages/web/dist/index.js"), None);
        assert_eq!(excluded("build/generated.rs"), Some("root_output"));
        assert_eq!(excluded("dist/app.js"), Some("root_output"));
        assert_eq!(excluded("coverage/lcov-report/app.js"), Some("root_output"));
    }

    #[test]
    fn package_stores_and_worktrees_are_excluded_at_any_depth() {
        assert_eq!(excluded("target/debug/build.rs"), Some("build_output"));
        assert_eq!(excluded("crates/a/target/x.rs"), Some("build_output"));
        assert_eq!(
            excluded("web/node_modules/x/index.js"),
            Some("package_store")
        );
        assert_eq!(excluded("vendor/github.com/x/y.go"), Some("package_store"));
        assert_eq!(
            excluded(".worktrees/copy/src/lib.rs"),
            Some("agent_worktree")
        );
        assert_eq!(
            excluded("a/.claude/worktrees/b/src/lib.rs"),
            Some("agent_worktree")
        );
        assert_eq!(excluded(".claude/settings.json"), None);
        assert_eq!(excluded("src/target.rs"), None);
        assert_eq!(excluded("build.rs"), None);
    }

    #[test]
    fn rules_anchor_output_directories_to_the_root() {
        let rules = override_rules().collect::<Vec<_>>();
        assert!(rules.contains(&"!/build/".to_owned()));
        assert!(rules.contains(&"!node_modules/".to_owned()));
        assert!(!rules.contains(&"!build/".to_owned()));
    }
}
