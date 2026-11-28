//! The Rust module tree as rustc loads it. A `mod name;` declaration names a
//! file relative to the directory of the module that declares it, and a
//! `use` path walks that tree from the file it is written in.

use super::super::PendingImport;
use super::super::languages::cargo_target_root;
use super::rust_declarations::{Declaration, FileSymbols, declared_module, module_symbols};
use crate::language::Language;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use weavatrix_graph::NodeId;

/// A module: its file and the inline modules entered inside that file.
type Module = (String, Vec<String>);
/// Each declaration's candidate files and the indexed one it loads.
type Resolved = Vec<(Vec<String>, Option<String>)>;

/// Passes over the declarations until the set of `#[path]`-loaded files,
/// whose children resolve in their own directory, stops changing.
const MAX_PASSES: usize = 16;

#[derive(Default)]
pub(in crate::analyzer::imports) struct RustTree {
    /// `(declaring file, declaration target)` -> the files rustc tries.
    declared: BTreeMap<(String, String), Vec<String>>,
    /// File -> inline-qualified module name (`a::x`) -> the file it loads.
    children: BTreeMap<String, BTreeMap<String, String>>,
    /// Module file -> every module that declares it.
    parents: BTreeMap<String, BTreeSet<Module>>,
    /// File -> the modules written inline in it.
    inline: BTreeMap<String, BTreeSet<String>>,
}

impl RustTree {
    pub(in crate::analyzer::imports) fn build(
        files: &BTreeMap<String, NodeId>,
        symbols: &FileSymbols,
        items: &[PendingImport],
    ) -> Self {
        let modules = module_symbols(files, symbols);
        let declarations = items
            .iter()
            .filter(|item| item.language == Language::Rust)
            .filter_map(|item| {
                let file = item.source_path.as_str();
                let name = declared_module(&item.import.span, modules.get(file))?;
                Declaration::parse(file, &item.import.target, name)
            })
            .collect::<Vec<_>>();
        let mut tree = Self::default();
        let mut declared_names = BTreeMap::<&str, BTreeSet<&str>>::new();
        for (declaration, (candidates, chosen)) in
            declarations.iter().zip(resolve(files, &declarations))
        {
            let file = declaration.file;
            declared_names
                .entry(file)
                .or_default()
                .insert(declaration.name);
            let key = (file.to_owned(), declaration.target.to_owned());
            tree.declared.insert(key, candidates);
            let Some(child) = chosen.filter(|child| child != file) else {
                continue;
            };
            let enclosing = declaration
                .enclosing
                .iter()
                .map(|(name, _)| (*name).to_owned())
                .collect::<Vec<_>>();
            let mut qualified = enclosing.clone();
            qualified.push(declaration.name.to_owned());
            tree.children
                .entry(file.to_owned())
                .or_default()
                .entry(qualified.join("::"))
                .or_insert_with(|| child.clone());
            tree.parents
                .entry(child)
                .or_default()
                .insert((file.to_owned(), enclosing));
        }
        for (file, names) in &modules {
            for (name, ..) in names {
                if !declared_names
                    .get(file)
                    .is_some_and(|known| known.contains(name))
                {
                    tree.inline
                        .entry((*file).to_owned())
                        .or_default()
                        .insert((*name).to_owned());
                }
            }
        }
        tree
    }

    /// The files rustc tries for a `mod` declaration in `file`.
    pub(in crate::analyzer::imports) fn declared(
        &self,
        file: &str,
        target: &str,
    ) -> Option<&[String]> {
        self.declared
            .get(&(file.to_owned(), target.to_owned()))
            .map(Vec::as_slice)
    }

    /// The file of the deepest module a `use` path walks into from `file`,
    /// when its first segment is `crate`, `self`, `super` or a module of
    /// `file`. A segment naming no module is an item of the module reached.
    /// `self::x` where the tree knows no module `x` is left to the layout.
    pub(in crate::analyzer::imports) fn use_file(
        &self,
        file: &str,
        target: &str,
    ) -> Option<String> {
        let path = target.split(" as ").next().unwrap_or(target);
        let mut segments = path
            .split("::")
            .map(|segment| segment.trim().trim_start_matches("r#"));
        let here = (file.to_owned(), Vec::new());
        let first = segments.next()?;
        let mut walked = first != "self";
        let mut module = match first {
            "crate" => (self.crate_root(file)?, Vec::new()),
            "self" => here,
            "super" => self.parent(&here)?,
            name => self.child(&here, name)?,
        };
        for segment in segments {
            module = match segment {
                "super" => self.parent(&module)?,
                "self" => module,
                name => match self.child(&module, name) {
                    Some(child) => child,
                    None if walked => break,
                    None => return None,
                },
            };
            walked = true;
        }
        Some(module.0)
    }

    fn child(&self, (file, inline): &Module, name: &str) -> Option<Module> {
        let mut qualified = inline.clone();
        qualified.push(name.to_owned());
        if let Some(child) = self
            .children
            .get(file)
            .and_then(|children| children.get(&qualified.join("::")))
        {
            return Some((child.clone(), Vec::new()));
        }
        self.inline
            .get(file)
            .is_some_and(|names| names.contains(name))
            .then(|| (file.clone(), qualified))
    }

    /// The enclosing module; a file several modules declare has none.
    fn parent(&self, (file, inline): &Module) -> Option<Module> {
        if let Some((_, outer)) = inline.split_last() {
            return Some((file.clone(), outer.to_vec()));
        }
        let parents = self.parents.get(file)?;
        (parents.len() == 1)
            .then(|| parents.iter().next().cloned())
            .flatten()
    }

    /// The crate root above `file`, when the declarations reach one.
    fn crate_root(&self, file: &str) -> Option<String> {
        let mut current = file.to_owned();
        let mut seen = BTreeSet::new();
        while self.parents.contains_key(&current) {
            if !seen.insert(current.clone()) {
                return None;
            }
            current = self.parent(&(current, Vec::new()))?.0;
        }
        let root = Path::new(&current);
        let stem = root.file_stem().and_then(|value| value.to_str());
        (matches!(stem, Some("lib" | "main")) || cargo_target_root(root)).then_some(current)
    }
}

/// Resolves every declaration, repeating while a pass finds new
/// `#[path]`-loaded files: their own declarations resolve beside them.
fn resolve(files: &BTreeMap<String, NodeId>, declarations: &[Declaration<'_>]) -> Resolved {
    let mut path_loaded = BTreeSet::new();
    let mut resolved = Vec::new();
    for _ in 0..MAX_PASSES {
        resolved = declarations
            .iter()
            .map(|declaration| {
                let candidates = declaration.candidates(&path_loaded);
                let chosen = candidates
                    .iter()
                    .find(|path| files.contains_key(*path))
                    .cloned();
                (candidates, chosen)
            })
            .collect::<Vec<_>>();
        let loaded = declarations
            .iter()
            .zip(&resolved)
            .filter(|(declaration, _)| declaration.path.is_some())
            .filter_map(|(_, (_, chosen))| chosen.clone())
            .collect::<BTreeSet<_>>();
        if loaded == path_loaded {
            break;
        }
        path_loaded = loaded;
    }
    resolved
}
