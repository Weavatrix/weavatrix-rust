//! Where rustc looks for the file of one `mod name;` declaration.
//!
//! A file's own declarations resolve in its directory when it is a `mod.rs`,
//! a crate root, or a file loaded through `#[path]` (rustc treats every such
//! file as a `mod.rs`), and otherwise in a directory named after the module.
//! A `#[path]` value is relative to the declaring file's directory at file
//! level, and to the enclosing inline module's directory inside one.
//! `#[cfg_attr(.., path = ..)]` is not read.

use super::super::languages::cargo_target_root;
use super::super::paths::has_extension;
use crate::analyzer::support::{normalize_join, normalized_path};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use weavatrix_graph::{NodeId, SourceSpan};

pub(super) type FileSymbols = HashMap<String, HashMap<String, Vec<NodeId>>>;
/// File -> the module symbols it declares, with their name position.
pub(super) type ModuleSymbols<'a> = BTreeMap<&'a str, Vec<(&'a str, u32, u32)>>;

/// One `mod name;` item, as the collector spells its target.
pub(super) struct Declaration<'a> {
    pub(super) file: &'a str,
    pub(super) target: &'a str,
    /// Enclosing inline modules, each with its `#[path]` directory.
    pub(super) enclosing: Vec<(&'a str, Option<&'a str>)>,
    pub(super) name: &'a str,
    pub(super) path: Option<&'a str>,
}

impl<'a> Declaration<'a> {
    /// `./file.rs` (a file-level `#[path]`), or `self::` followed by the
    /// enclosing inline modules and the declared one, each `name` or
    /// `name=path`.
    pub(super) fn parse(file: &'a str, target: &'a str, name: &'a str) -> Option<Self> {
        if target.starts_with(['.', '/']) {
            return Some(Self {
                file,
                target,
                enclosing: Vec::new(),
                name,
                path: Some(target),
            });
        }
        let mut segments = target
            .strip_prefix("self::")?
            .split("::")
            .map(|segment| match segment.split_once('=') {
                Some((name, path)) => (name, Some(path)),
                None => (segment, None),
            })
            .collect::<Vec<_>>();
        let (name, path) = segments.pop()?;
        Some(Self {
            file,
            target,
            enclosing: segments,
            name,
            path,
        })
    }

    /// The files rustc tries for this declaration, in order.
    pub(super) fn candidates(&self, path_loaded: &BTreeSet<String>) -> Vec<String> {
        let source = Path::new(self.file);
        let directory = source.parent().unwrap_or_else(|| Path::new(""));
        let mut bases = module_dirs(source, path_loaded.contains(self.file));
        for (depth, (name, path)) in self.enclosing.iter().enumerate() {
            for base in &mut bases {
                *base = match path {
                    // At file level `#[path]` starts from the file's directory,
                    // not from the directory named after a non-`mod.rs` file.
                    Some(path) if depth == 0 => PathBuf::from(normalize_join(directory, path)),
                    Some(path) => PathBuf::from(normalize_join(base, path)),
                    None => base.join(name),
                };
            }
        }
        let mut candidates = Vec::new();
        for base in bases {
            let found = match self.path {
                Some(path) if self.enclosing.is_empty() => vec![normalize_join(directory, path)],
                Some(path) => vec![normalize_join(&base, path)],
                None => vec![
                    normalized_path(&base.join(format!("{}.rs", self.name))),
                    normalized_path(&base.join(self.name).join("mod.rs")),
                ],
            };
            for candidate in found {
                if !candidates.contains(&candidate) {
                    candidates.push(candidate);
                }
            }
        }
        candidates
    }
}

/// The directories this file's `mod` declarations resolve in, most likely
/// first. A Cargo target root other than `lib.rs`/`main.rs` may also be
/// declared as a module by another root, so its named directory follows.
fn module_dirs(source: &Path, path_loaded: bool) -> Vec<PathBuf> {
    let parent = source
        .parent()
        .unwrap_or_else(|| Path::new(""))
        .to_path_buf();
    let stem = source
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or_default();
    if path_loaded || matches!(stem, "mod" | "lib" | "main") {
        return vec![parent];
    }
    let named = parent.join(stem);
    if cargo_target_root(source) {
        vec![parent, named]
    } else {
        vec![named]
    }
}

pub(super) fn module_symbols<'a>(
    files: &'a BTreeMap<String, NodeId>,
    symbols: &'a FileSymbols,
) -> ModuleSymbols<'a> {
    let mut modules = ModuleSymbols::new();
    for path in files.keys().filter(|path| has_extension(path, "rs")) {
        let Some(names) = symbols.get(path) else {
            continue;
        };
        for (name, ids) in names {
            for (line, column) in ids.iter().filter_map(|id| module_position(id.as_str())) {
                modules
                    .entry(path.as_str())
                    .or_default()
                    .push((name.as_str(), line, column));
            }
        }
    }
    for declared in modules.values_mut() {
        declared.sort_unstable_by_key(|(name, line, column)| (*line, *column, *name));
    }
    modules
}

fn module_position(id: &str) -> Option<(u32, u32)> {
    if !id.contains("#module:") {
        return None;
    }
    let (_, position) = id.rsplit_once('@')?;
    let (line, column) = position.split_once(':')?;
    Some((line.parse().ok()?, column.parse().ok()?))
}

/// The module a `mod name;` item declares: the module symbol inside its span.
pub(super) fn declared_module<'a>(
    span: &SourceSpan,
    modules: Option<&Vec<(&'a str, u32, u32)>>,
) -> Option<&'a str> {
    let start = (span.start.line, span.start.column);
    let end = (span.end.line, span.end.column);
    modules?
        .iter()
        .find(|(_, line, column)| (start..=end).contains(&(*line, *column)))
        .map(|(name, ..)| *name)
}
