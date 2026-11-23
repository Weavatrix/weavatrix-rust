//! Bounded source fragments for the clone passes weavatrix-clone's own
//! repository scan cannot make: across repositories, over the nested output
//! directories the graph reads, and between the runs `partition` plans.
//!
//! Multi-repository paths are `{index}{MARK}{relative}` so two trees can both
//! contain `src/lib.rs` and still be one `CloneDetector` input.

mod partition;
mod ranges;

pub(super) use partition::{Plan, plan, runs};

use super::depends::Repo;
use crate::engine::RepositoryState;
use ranges::{brace_ranges, python_ranges, whole_range};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use weavatrix_clone::{CloneDetector, CloneReport, Language, SourceFragment, SourceSpan};
use weavatrix_scan::{ScanOptions, Scanner};

pub(super) const MARK: char = '\u{1}';

const MAX_FILES: usize = 2_500;
const MAX_SEEN: u64 = 200_000;
const MAX_BYTES: u64 = 1_500_000;

pub(super) fn collect(repos: &[Repo], declarative: bool) -> (Vec<SourceFragment>, usize) {
    let mut fragments = Vec::new();
    let mut files = 0_usize;
    for (index, repo) in repos.iter().enumerate() {
        let mut paths = Vec::new();
        walk(&repo.root, declarative, &mut paths);
        paths.sort();
        paths.truncate(MAX_FILES);
        for path in paths {
            let Some(text) = read_source(&path) else {
                continue;
            };
            let relative = relative_path(&repo.root, &path);
            let encoded = format!("{index}{MARK}{relative}");
            let made = fragment_file(&encoded, &text);
            if made.is_empty() {
                continue;
            }
            files += 1;
            fragments.extend(made);
        }
    }
    (fragments, files)
}

/// The function-fragment pass over every graph file, for what the planned
/// repository runs cannot report: files under a nested `build`, `dist` or
/// `coverage` directory (the clone scanner prunes them by name), loose files
/// no run covers, and pairs whose two sides two different runs read. Only
/// such pairs are kept; the rest is the repository detector's work.
/// Returns the pairs, the nested-output files read and the loose files read.
pub(super) fn fragment_pass(
    state: &RepositoryState,
    detector: CloneDetector,
    plan: &Plan,
) -> Result<Option<(CloneReport, usize, usize)>, String> {
    let files = state
        .scan_report()
        .files
        .iter()
        .filter(|file| allowed(&file.absolute, true))
        .map(|file| (file.relative.replace('\\', "/"), &file.absolute))
        .collect::<Vec<_>>();
    let nested = files
        .iter()
        .filter(|(relative, _)| crate::analyzer::scan_policy::under_nested_output(relative))
        .map(|(relative, _)| relative.clone())
        .collect::<BTreeSet<_>>();
    if nested.is_empty() && plan.loose.is_empty() && plan.roots.len() < 2 {
        return Ok(None);
    }
    let hidden = |path: &str| nested.contains(path) || plan.loose.contains(path);
    let mut fragments = Vec::new();
    let (mut nested_read, mut loose_read) = (0_usize, 0_usize);
    for (relative, absolute) in &files {
        let Some(text) = read_source(absolute) else {
            continue;
        };
        let made = fragment_file(relative, &text);
        nested_read += usize::from(nested.contains(relative) && !made.is_empty());
        loose_read += usize::from(plan.loose.contains(relative) && !made.is_empty());
        fragments.extend(made);
    }
    let mut report = detector.detect(&fragments).map_err(super::clone_error)?;
    report.pairs.retain(|pair| {
        hidden(&pair.left.path)
            || hidden(&pair.right.path)
            || plan.root_of(&pair.left.path) != plan.root_of(&pair.right.path)
    });
    Ok(Some((report, nested_read, loose_read)))
}
/// The graph scanner's selection: ignore files and the shared directory
/// policy, so a nested `build/` module is read and a gitignored bundle is not.
fn walk(root: &Path, declarative: bool, paths: &mut Vec<PathBuf>) {
    let mut options = ScanOptions::default()
        .metadata_only()
        .selected_files_only()
        .with_max_entries(Some(MAX_SEEN));
    options.max_file_bytes = MAX_BYTES;
    options.override_rules.push("!/.weavatrix/".to_owned());
    crate::analyzer::scan_policy::apply(&mut options, root);
    let Ok(report) = Scanner::new(root).options(options).scan() else {
        return;
    };
    paths.extend(
        report
            .files
            .into_iter()
            .map(|file| file.absolute)
            .filter(|path| allowed(path, declarative)),
    );
}

fn allowed(path: &Path, declarative: bool) -> bool {
    let Some(extension) = path.extension().and_then(|value| value.to_str()) else {
        return false;
    };
    let extension = extension.to_ascii_lowercase();
    let code = "bash c cc cjs cpp cs cts cxx go h hh hpp htm html hxx java js jsx md mdx mjs mts py pyi rs sh sql psql svelte ts tsx vue xml zsh";
    if !declarative
        && "html htm md mdx psql sql svelte vue xml"
            .split(' ')
            .any(|item| item == extension)
    {
        return false;
    }
    code.split(' ').any(|item| item == extension)
}

fn read_source(path: &Path) -> Option<String> {
    let length = std::fs::metadata(path).ok()?.len();
    if length == 0 || length > MAX_BYTES {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

fn relative_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .filter_map(|component| component.as_os_str().to_str())
        .collect::<Vec<_>>()
        .join("/")
}

fn fragment_file(path: &str, text: &str) -> Vec<SourceFragment> {
    let language = Language::from_path(Path::new(path));
    let ranges = match language {
        Language::Python => python_ranges(text),
        Language::Sql | Language::Markup | Language::Text => Vec::new(),
        _ => brace_ranges(text),
    };
    let ranges = if ranges.is_empty() {
        whole_range(text)
    } else {
        ranges
    };
    let starts = line_starts(text);
    ranges
        .into_iter()
        .enumerate()
        .filter_map(|(ordinal, (start, end))| {
            let start_byte = *starts.get(start)?;
            let end_byte = starts.get(end + 1).copied().unwrap_or(text.len());
            let slice = text.get(start_byte..end_byte)?;
            SourceFragment::new(
                format!("{path}#{ordinal}"),
                path,
                language,
                SourceSpan {
                    start_byte,
                    end_byte,
                    start_line: u32::try_from(start + 1).unwrap_or(u32::MAX),
                    end_line: u32::try_from(end + 1).unwrap_or(u32::MAX),
                },
                slice,
            )
            .ok()
        })
        .collect()
}

fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    for (index, character) in text.char_indices() {
        if character == '\n' {
            starts.push(index + 1);
        }
    }
    starts
}
