//! Language-native scope facts the generic import edges do not carry: the
//! Rust module tree with every `use`, and the package each Go import names.

mod go;
mod rust_declarations;
mod rust_tree;

use super::PendingImport;
use super::languages::{cargo_package_name, normalize_crate};
use super::resolution::ResolutionContext;
use super::scopes::{RustScopes, RustUse};
use crate::language::Language;
pub(super) use go::{GoModules, described, go_modules, go_scopes, module_directory};
use rust_declarations::{FileSymbols, declared_module, module_symbols};
pub(super) use rust_tree::RustTree;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use weavatrix_graph::NodeId;

/// Workspace crate roots: normalized crate name -> `src` directory, by the
/// directory name and by the `[package]` name its `Cargo.toml` declares.
pub(super) fn rust_roots(
    files: &BTreeMap<String, NodeId>,
    root: &Path,
    repository_label: &str,
) -> BTreeMap<String, String> {
    let mut roots = BTreeMap::new();
    for path in files.keys() {
        let Some(crate_root) = path
            .strip_suffix("/src/lib.rs")
            .or_else(|| path.strip_suffix("/src/main.rs"))
        else {
            continue;
        };
        let Some(name) = Path::new(crate_root)
            .file_name()
            .and_then(|value| value.to_str())
        else {
            continue;
        };
        roots.insert(normalize_crate(name), format!("{crate_root}/src"));
        if let Ok(manifest) = std::fs::read_to_string(root.join(crate_root).join("Cargo.toml"))
            && let Some(package) = cargo_package_name(&manifest)
        {
            roots.insert(normalize_crate(&package), format!("{crate_root}/src"));
        }
    }
    if files.contains_key("src/lib.rs") || files.contains_key("src/main.rs") {
        roots.insert(normalize_crate(repository_label), "src".to_owned());
        if let Ok(manifest) = std::fs::read_to_string(root.join("Cargo.toml"))
            && let Some(package) = cargo_package_name(&manifest)
        {
            roots.insert(normalize_crate(&package), "src".to_owned());
        }
    }
    roots
}

/// A `mod name;` item is recognized by the module symbol inside its span,
/// which also names the module a `#[path]` attribute points elsewhere. Every
/// other Rust import is a `use`, recorded with its alias or glob.
pub(super) fn rust_scopes(
    context: &ResolutionContext<'_>,
    files: &BTreeMap<String, NodeId>,
    symbols: &FileSymbols,
    items: &[&PendingImport],
) -> RustScopes {
    let mut scopes = RustScopes::default();
    if !items.iter().any(|item| item.language == Language::Rust) {
        return scopes;
    }
    let modules = module_symbols(files, symbols);
    let mut declared = BTreeMap::<&str, BTreeSet<&str>>::new();
    for item in items.iter().filter(|item| item.language == Language::Rust) {
        let file = item.source_path.as_str();
        if let Some(name) = declared_module(&item.import.span, modules.get(file)) {
            declared.entry(file).or_default().insert(name);
            if let Some(child) = context.local_path(item).filter(|child| child != file) {
                scopes
                    .children
                    .entry(file.to_owned())
                    .or_default()
                    .insert(name.to_owned(), child.clone());
                scopes
                    .parents
                    .entry(child)
                    .or_default()
                    .insert(file.to_owned());
            }
        } else if let Some(entry) = use_entry(&item.import.target) {
            scopes.uses.entry(file.to_owned()).or_default().push(entry);
        } else if item.import.target.starts_with(['.', '/'])
            && let Some(module_file) = context.local_path(item)
        {
            // `use syntax::first_value;` under `#[path = "scan/syntax.rs"] mod
            // syntax;` reaches here as the file; its binding keeps the item.
            let entries = item.import.bindings.iter().map(|binding| RustUse {
                local: binding.local.clone(),
                path: (binding.imported != "*")
                    .then(|| binding.imported.clone())
                    .into_iter()
                    .collect(),
                module_file: Some(module_file.clone()),
            });
            scopes
                .uses
                .entry(file.to_owned())
                .or_default()
                .extend(entries);
        }
    }
    for (file, names) in &modules {
        for (name, ..) in names {
            if !declared.get(file).is_some_and(|known| known.contains(name)) {
                scopes
                    .inline
                    .entry((*file).to_owned())
                    .or_default()
                    .insert((*name).to_owned());
            }
        }
    }
    scopes.crates = context.rust_crate_roots();
    scopes.bound = scopes
        .uses
        .values()
        .flatten()
        .filter(|entry| entry.local != "*")
        .map(|entry| entry.local.clone())
        .collect();
    scopes
}

/// `a::b::c`, `a::b as c`, `a::{self as c}`, `a::b::*`, and `a::b::self`.
/// A `#[path]` alias already rewritten to a file, an unparsed group, and
/// `as _` bind no name.
fn use_entry(target: &str) -> Option<RustUse> {
    if target.starts_with(['.', '/']) || target.contains(['{', '}']) {
        return None;
    }
    let (path, alias) = match target.split_once(" as ") {
        Some((path, alias)) => (path.trim(), Some(alias.trim())),
        None => (target.trim(), None),
    };
    let mut path = path
        .split("::")
        .map(|segment| segment.trim().trim_start_matches("r#").to_owned())
        .collect::<Vec<_>>();
    let last = path.last()?.clone();
    let local = match alias {
        Some("_") => return None,
        Some(alias) => {
            if last == "self" {
                path.pop();
            }
            alias.to_owned()
        }
        None if last == "*" || last == "self" => {
            path.pop();
            if last == "*" {
                last
            } else {
                path.last()?.clone()
            }
        }
        None => last,
    };
    (!path.is_empty() && !local.is_empty()).then_some(RustUse {
        local,
        path,
        module_file: None,
    })
}
