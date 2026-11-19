//! The package each Go import name refers to.

use super::super::PendingImport;
use super::super::paths::{clean_specifier, has_extension, join_relative};
use super::super::resolution::ResolutionContext;
use super::super::scopes::GoScopes;
use crate::language::Language;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;
use std::path::Path;
use weavatrix_graph::NodeId;

/// `(module path, module directory)` for every `go.mod` above a Go file,
/// longest module path first.
pub(in crate::analyzer::imports) type GoModules = Vec<(String, String)>;

/// Every Go import name, mapped to the repository package directory it
/// names, or to `None` for the standard library or a third-party module.
pub(in crate::analyzer::imports) fn go_scopes(
    context: &ResolutionContext<'_>,
    files: &BTreeMap<String, NodeId>,
    items: &[&PendingImport],
) -> GoScopes {
    let mut scopes = GoScopes::default();
    for item in items.iter().filter(|item| item.language == Language::Go) {
        let specifier = clean_specifier(&item.import.target);
        let file = &item.source_path;
        let directory = context
            .go_directory(item)
            .filter(|directory| has_go_files(files, directory));
        for binding in &item.import.bindings {
            if binding.local == "*" {
                if let Some(directory) = &directory {
                    scopes
                        .dots
                        .entry(file.clone())
                        .or_default()
                        .push(directory.clone());
                }
                continue;
            }
            let aliases = scopes.aliases.entry(file.clone()).or_default();
            aliases.insert(binding.local.clone(), directory.clone());
            if specifier.rsplit('/').next() == Some(binding.local.as_str()) {
                for name in go_package_names(&specifier) {
                    aliases.entry(name).or_insert_with(|| directory.clone());
                }
            }
        }
    }
    scopes
}

/// The names an import without an alias may bind besides its last path
/// segment. The package clause decides, and outside the repository it is not
/// visible, so the conventional spellings count: `math/rand/v2` is `rand`,
/// `gopkg.in/yaml.v3` is `yaml`, `github.com/mattn/go-sqlite3` is `sqlite3`.
fn go_package_names(specifier: &str) -> Vec<String> {
    let major = |text: &str| {
        text.strip_prefix('v')
            .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
    };
    let mut segments = specifier.rsplit('/');
    let last = segments.next().unwrap_or(specifier);
    let mut base = if major(last) {
        segments.next().unwrap_or(last)
    } else {
        last
    };
    if let Some((name, version)) = base.rsplit_once('.')
        && major(version)
    {
        base = name;
    }
    let mut names = vec![base];
    names.extend(base.strip_prefix("go-"));
    names.extend(base.strip_suffix("-go"));
    names
        .into_iter()
        .filter(|name| {
            *name != last
                && name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
        .map(str::to_owned)
        .collect()
}

/// The module path comes from the nearest `go.mod`, so a module still
/// resolves after its repository directory is renamed (`edgehawk.com/flowgen`
/// checked out as `flowdb-gen`). Read from disk like `Cargo.toml` and
/// `tsconfig.json`.
pub(in crate::analyzer::imports) fn go_modules(
    files: &BTreeMap<String, NodeId>,
    root: &Path,
) -> GoModules {
    let mut checked = BTreeSet::new();
    let mut modules = Vec::new();
    for path in files.keys().filter(|path| has_extension(path, "go")) {
        let mut directory = parent_directory(path);
        while checked.insert(directory.clone()) {
            let manifest = std::fs::read_to_string(root.join(&directory).join("go.mod")).ok();
            if let Some(module) = manifest.as_deref().and_then(module_path) {
                modules.push((module, directory.clone()));
                break;
            }
            if directory.is_empty() {
                break;
            }
            directory = parent_directory(&directory);
        }
    }
    modules.sort_by(|left, right| {
        right
            .0
            .len()
            .cmp(&left.0.len())
            .then_with(|| left.cmp(right))
    });
    modules
}

fn parent_directory(path: &str) -> String {
    path.rsplit_once('/')
        .map_or_else(String::new, |(directory, _)| directory.to_owned())
}

fn module_path(manifest: &str) -> Option<String> {
    manifest.lines().find_map(|line| {
        let line = line.split("//").next()?.trim();
        let rest = line.strip_prefix("module")?;
        if !rest.starts_with(char::is_whitespace) {
            return None;
        }
        let module = rest.trim().trim_matches('"');
        (!module.is_empty()).then(|| module.to_owned())
    })
}

/// The package directory an import path names under a known module.
pub(in crate::analyzer::imports) fn module_directory(
    modules: &[(String, String)],
    specifier: &str,
) -> Option<String> {
    modules.iter().find_map(|(module, directory)| {
        let rest = specifier.strip_prefix(module.as_str())?;
        (rest.is_empty() || rest.starts_with('/')).then(|| join_relative(directory, rest))
    })
}

/// Whether a `go.mod` module contains this file. Inside one, an import path
/// is either under a known module or outside the repository.
pub(in crate::analyzer::imports) fn described(modules: &[(String, String)], file: &str) -> bool {
    modules.iter().any(|(_, directory)| {
        directory.is_empty()
            || file
                .strip_prefix(directory.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
    })
}

fn has_go_files(files: &BTreeMap<String, NodeId>, directory: &str) -> bool {
    let prefix = if directory.is_empty() {
        String::new()
    } else {
        format!("{directory}/")
    };
    files
        .range::<String, _>((Bound::Included(&prefix), Bound::Unbounded))
        .take_while(|(path, _)| path.starts_with(&prefix))
        .any(|(path, _)| has_extension(path, "go") && !path[prefix.len()..].contains('/'))
}
