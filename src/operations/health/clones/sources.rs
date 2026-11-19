//! Bounded source fragments for the clone passes weavatrix-clone's own
//! repository scan cannot make: across repositories, and over the nested
//! output directories the graph reads.
//!
//! Multi-repository paths are `{index}{MARK}{relative}` so two trees can both
//! contain `src/lib.rs` and still be one `CloneDetector` input.

use super::depends::Repo;
use crate::engine::RepositoryState;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use weavatrix_clone::{CloneDetector, CloneReport, Language, SourceFragment, SourceSpan};
use weavatrix_scan::{ScanOptions, Scanner};

pub(super) const MARK: char = '\u{1}';

const MAX_FILES: usize = 2_500;
const MAX_SEEN: u64 = 200_000;
const MAX_BYTES: u64 = 1_500_000;
const MAX_FRAGMENT_LINES: usize = 400;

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

/// The graph's files that weavatrix-clone's own scan never reads: those under
/// a nested `build`, `dist` or `coverage` directory, which its standard skip
/// list prunes by name. They are compared with every graph file by function
/// fragment, the pass the multi-repository mode uses, and only pairs that
/// touch one of them are kept; the rest is the repository detector's work.
/// Returns the pairs and how many such files were read.
pub(super) fn nested_output_pass(
    state: &RepositoryState,
    detector: CloneDetector,
) -> Result<Option<(CloneReport, usize)>, String> {
    let files = state
        .scan_report()
        .files
        .iter()
        .filter(|file| allowed(&file.absolute, true))
        .map(|file| (file.relative.replace('\\', "/"), &file.absolute))
        .collect::<Vec<_>>();
    let hidden = files
        .iter()
        .filter(|(relative, _)| crate::analyzer::scan_policy::under_nested_output(relative))
        .map(|(relative, _)| relative.clone())
        .collect::<BTreeSet<_>>();
    if hidden.is_empty() {
        return Ok(None);
    }
    let mut fragments = Vec::new();
    let mut read = 0_usize;
    for (relative, absolute) in &files {
        let Some(text) = read_source(absolute) else {
            continue;
        };
        let made = fragment_file(relative, &text);
        read += usize::from(hidden.contains(relative) && !made.is_empty());
        fragments.extend(made);
    }
    let mut report = detector
        .detect(&fragments)
        .map_err(|error| error.to_string())?;
    report
        .pairs
        .retain(|pair| hidden.contains(&pair.left.path) || hidden.contains(&pair.right.path));
    Ok(Some((report, read)))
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
    crate::analyzer::scan_policy::apply(&mut options);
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

fn whole_range(text: &str) -> Vec<(usize, usize)> {
    let lines = text.lines().count();
    if (2..=MAX_FRAGMENT_LINES).contains(&lines) {
        vec![(0, lines - 1)]
    } else {
        Vec::new()
    }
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

fn python_ranges(text: &str) -> Vec<(usize, usize)> {
    let lines = text.lines().collect::<Vec<_>>();
    let mut ranges = Vec::new();
    for (start, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        if !trimmed.starts_with("def ") && !trimmed.starts_with("async def ") {
            continue;
        }
        let indentation = line.len() - trimmed.len();
        let mut end = start;
        for (index, candidate) in lines.iter().enumerate().skip(start + 1) {
            if candidate.trim().is_empty() {
                continue;
            }
            if candidate.len() - candidate.trim_start().len() <= indentation {
                break;
            }
            end = index;
            if end - start + 1 >= MAX_FRAGMENT_LINES {
                break;
            }
        }
        if end.saturating_sub(start) + 1 >= 3 {
            ranges.push((start, end));
        }
    }
    ranges
}

fn brace_ranges(text: &str) -> Vec<(usize, usize)> {
    let lines = text.lines().collect::<Vec<_>>();
    let mut ranges = Vec::new();
    let mut depth = 0_i32;
    let mut active = None::<(usize, i32)>;
    for (index, line) in lines.iter().enumerate() {
        let cleaned = strip_noise(line);
        let opens =
            i32::try_from(cleaned.bytes().filter(|byte| *byte == b'{').count()).unwrap_or(i32::MAX);
        let closes =
            i32::try_from(cleaned.bytes().filter(|byte| *byte == b'}').count()).unwrap_or(i32::MAX);
        if active.is_none() && depth <= 1 && opens > closes && looks_callable(&cleaned) {
            active = Some((index, depth));
        }
        depth += opens - closes;
        if let Some((start, parent)) = active {
            let span = index - start + 1;
            if depth <= parent || span >= MAX_FRAGMENT_LINES {
                if span >= 3 {
                    ranges.push((start, index));
                }
                active = None;
            }
        }
    }
    ranges
}

fn looks_callable(line: &str) -> bool {
    let trimmed = line.trim_start();
    if [
        "catch ", "catch(", "else", "for ", "for(", "if ", "if(", "match ", "switch ", "switch(",
        "try ", "while ", "while(",
    ]
    .iter()
    .any(|prefix| trimmed.starts_with(prefix))
    {
        return false;
    }
    trimmed.contains('(')
        || trimmed.contains("fn ")
        || trimmed.contains("func ")
        || trimmed.contains("function ")
}

fn strip_noise(line: &str) -> String {
    let mut output = String::new();
    let mut quote = None;
    let mut escaped = false;
    let mut chars = line.chars().peekable();
    while let Some(character) = chars.next() {
        if quote.is_none() && (character == '#' || (character == '/' && chars.peek() == Some(&'/')))
        {
            break;
        }
        if escaped {
            escaped = false;
            continue;
        }
        if character == '\\' && quote.is_some() {
            escaped = true;
            continue;
        }
        if matches!(character, '"' | '\'' | '`') {
            if quote == Some(character) {
                quote = None;
            } else if quote.is_none() {
                quote = Some(character);
            }
            continue;
        }
        if quote.is_none() {
            output.push(character);
        }
    }
    output
}
