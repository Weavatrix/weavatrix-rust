//! The roots `search_code` walks, so search reads the files the graph reads.
//!
//! weavatrix-search walks with weavatrix-scan 0.4, whose standard skip list
//! prunes `build`, `dist` and `coverage` at any depth and cannot be switched
//! off through this crate. Each nested one the graph keeps is searched as one
//! more root and its root-relative paths are rewritten into repository paths.

use std::path::{Path, PathBuf};
use weavatrix_search::{
    ScanOptions, SearchOptions, SearchQuery, SearchReport, Searcher, recommended_scan_options,
};

pub(in crate::operations) struct Roots<'a> {
    pub(in crate::operations) root: &'a Path,
    /// Repository-relative nested output directories, each its own root.
    pub(in crate::operations) nested: Vec<String>,
}

impl Roots<'_> {
    pub(in crate::operations) fn all(&self) -> Vec<PathBuf> {
        std::iter::once(self.root.to_path_buf())
            .chain(self.nested_paths())
            .collect()
    }

    pub(in crate::operations) fn nested_paths(&self) -> Vec<PathBuf> {
        self.nested
            .iter()
            .map(|relative| self.root.join(relative))
            .collect()
    }

    /// Repository prefix per root index of a search over `all()`.
    pub(in crate::operations) fn prefixes(&self) -> Vec<Option<&str>> {
        std::iter::once(None)
            .chain(self.nested.iter().map(|relative| Some(relative.as_str())))
            .collect()
    }

    /// Repository prefix per root index of a search over `nested_paths()`.
    pub(in crate::operations) fn nested_prefixes(&self) -> Vec<Option<&str>> {
        self.nested
            .iter()
            .map(|relative| Some(relative.as_str()))
            .collect()
    }
}

/// Rewrites root-relative paths of nested roots into repository paths.
pub(in crate::operations) fn relocate(
    mut report: SearchReport,
    prefixes: &[Option<&str>],
) -> SearchReport {
    let prefix = |index: usize| prefixes.get(index).copied().flatten();
    for item in &mut report.matches {
        if let Some(prefix) = prefix(item.root_index) {
            item.path = format!("{prefix}/{}", item.path);
        }
        item.root_index = 0;
    }
    for item in &mut report.matched_files {
        if let Some(prefix) = prefix(item.root_index) {
            item.path = format!("{prefix}/{}", item.path);
        }
        item.root_index = 0;
    }
    if prefixes.len() > 1 {
        report.matches.sort_by(|left, right| {
            (&left.path, left.line_number).cmp(&(&right.path, right.line_number))
        });
    }
    report
}

/// The widest re-query that still keeps every match of a truncated search.
const WIDEST: usize = 10_000;

/// A multi-root search with the first `asked` matches by repository path.
///
/// weavatrix-search ranks matches root first, so a truncated answer over
/// several roots holds the repository root's first matches and crowds out
/// every nested root. When all matches fit `WIDEST`, `rerun` collects them
/// and the first `asked` by path are kept; the totals are the same either way.
pub(in crate::operations) fn first_by_path(
    report: SearchReport,
    roots: &Roots<'_>,
    asked: usize,
    rerun: impl FnOnce(usize) -> Result<SearchReport, String>,
) -> Result<SearchReport, String> {
    let total = usize::try_from(report.matching_lines).unwrap_or(usize::MAX);
    if !report.truncated || roots.nested.is_empty() || total > WIDEST {
        return Ok(relocate(report, &roots.prefixes()));
    }
    let mut widened = relocate(rerun(total.max(asked))?, &roots.prefixes());
    widened
        .matched_files
        .sort_by(|left, right| left.path.cmp(&right.path));
    widened.matches.truncate(asked);
    widened.matched_files.truncate(asked);
    widened.truncated = true;
    Ok(widened)
}

/// Folds a relocated nested-root search into the root search, keeping the
/// matches `keep` accepts and the first `max` of them by path.
fn merge(report: &mut SearchReport, extra: SearchReport, keep: impl Fn(&str) -> bool, max: usize) {
    report
        .matches
        .extend(extra.matches.into_iter().filter(|item| keep(&item.path)));
    report.matches.sort_by(|left, right| {
        (&left.path, left.line_number).cmp(&(&right.path, right.line_number))
    });
    report.matched_files.extend(extra.matched_files);
    report.files_searched = report.files_searched.saturating_add(extra.files_searched);
    report.bytes_searched = report.bytes_searched.saturating_add(extra.bytes_searched);
    report.truncated |= extra.truncated;
    if report.matches.len() > max {
        report.matches.truncate(max);
        report.truncated = true;
    }
}

/// The search crate's options for the repository root, with the graph's
/// directory policy. The policy goes after `glob`: the later rule wins, so a
/// glob cannot reopen a package store.
pub(in crate::operations) fn scan_options(
    root: &Path,
    options: &SearchOptions,
    glob: Option<&str>,
) -> ScanOptions {
    let mut scan = recommended_scan_options(&[root.to_path_buf()], options);
    scan.override_rules.extend(glob.map(str::to_owned));
    scan.override_rules
        .extend(crate::analyzer::scan_policy::override_rules());
    // A nested root still honours the repository's own ignore files. Only at a
    // repository root: there it changes nothing for the root itself, as the
    // graph's scan reads the same files from the same root.
    scan.ignore_policy.parent_rules = root.join(".git").exists();
    scan
}

pub(in crate::operations) fn filesystem(
    roots: &Roots<'_>,
    query: SearchQuery,
    options: &SearchOptions,
    glob: Option<&str>,
) -> Result<SearchReport, String> {
    let Some(glob) = glob else {
        let report = search(roots.root, &roots.all(), query.clone(), options, None)?;
        return first_by_path(report, roots, options.max_results, |widest| {
            let widened = options.clone().with_max_results(widest);
            search(roots.root, &roots.all(), query, &widened, None)
        });
    };
    let mut report = search(
        roots.root,
        &[roots.root.to_path_buf()],
        query.clone(),
        options,
        Some(glob),
    )?;
    if roots.nested.is_empty() {
        return Ok(report);
    }
    // The glob names repository paths, so nested roots are filtered after
    // relocation, from all of their matches rather than the first few.
    let widened = options.clone().with_max_results(WIDEST);
    let extra = search(roots.root, &roots.nested_paths(), query, &widened, None)?;
    let extra = relocate(extra, &roots.nested_prefixes());
    let keep = |path: &str| super::path_matches_glob(path, glob);
    merge(&mut report, extra, keep, options.max_results.max(1));
    super::recount(&mut report, glob);
    Ok(report)
}

/// One search over `paths`, with the scan options of the `repository` root.
fn search(
    repository: &Path,
    paths: &[PathBuf],
    query: SearchQuery,
    options: &SearchOptions,
    glob: Option<&str>,
) -> Result<SearchReport, String> {
    let Some((first, rest)) = paths.split_first() else {
        return Err("search needs at least one root".to_owned());
    };
    Searcher::new(first, query)
        .options(options.clone())
        .extend_roots(rest.iter().cloned())
        .scan_options(scan_options(repository, options, glob))
        .search()
        .map_err(|error| error.to_string())
}
