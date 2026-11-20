//! The import surface each source file can name, as reference resolution
//! sees it.

use std::collections::{BTreeMap, BTreeSet};

/// The exact local import surface available to each source file.
#[derive(Default)]
pub(in crate::analyzer) struct ImportScopes {
    /// Imported files plus everything reachable through re-export barrels.
    pub(super) files: BTreeMap<String, BTreeSet<String>>,
    /// Exact local name -> exported name and defining import path.
    pub(super) bindings: BTreeMap<String, BTreeMap<String, BTreeSet<ImportedBinding>>>,
    pub(super) rust: RustScopes,
    pub(super) go: GoScopes,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::analyzer) struct ImportedBinding {
    pub(in crate::analyzer) path: String,
    pub(in crate::analyzer) imported: String,
    /// Whether `path` was reached through the imported module's re-export
    /// surface rather than named directly by the import specifier.
    pub(in crate::analyzer) forwarded: bool,
}

impl ImportScopes {
    pub(in crate::analyzer) fn files(&self, source: &str) -> Option<&BTreeSet<String>> {
        self.files.get(source)
    }

    pub(in crate::analyzer) fn bindings(
        &self,
        source: &str,
        local: &str,
    ) -> Option<&BTreeSet<ImportedBinding>> {
        self.bindings.get(source)?.get(local)
    }

    pub(in crate::analyzer) fn rust(&self) -> &RustScopes {
        &self.rust
    }

    pub(in crate::analyzer) fn go(&self) -> &GoScopes {
        &self.go
    }
}

/// The Rust module tree as the source declares it, and every `use`.
#[derive(Default)]
pub(in crate::analyzer) struct RustScopes {
    /// File -> `mod name;` -> the file that module lives in (`#[path]` too).
    pub(super) children: BTreeMap<String, BTreeMap<String, String>>,
    /// Module file -> every file that declares it with `mod`.
    pub(super) parents: BTreeMap<String, BTreeSet<String>>,
    /// File -> modules whose bodies are written inline in that file.
    pub(super) inline: BTreeMap<String, BTreeSet<String>>,
    /// File -> its `use` declarations, private and public alike.
    pub(super) uses: BTreeMap<String, Vec<RustUse>>,
    /// Normalized crate name -> crate root file, for workspace crates.
    pub(super) crates: BTreeMap<String, String>,
    /// Every name some `use` binds, glob imports aside.
    pub(super) bound: BTreeSet<String>,
}

/// One name a `use` declaration brings into a module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::analyzer) struct RustUse {
    /// The name bound in the module, or `*` for a glob import.
    pub(in crate::analyzer) local: String,
    /// The path as written, made relative to the file, without the alias.
    /// Under `module_file` it holds only the imported item (none for a glob).
    pub(in crate::analyzer) path: Vec<String>,
    /// The file a `#[path]` module alias resolved to, when the alias was
    /// rewritten to that file before the module walk could read it.
    pub(in crate::analyzer) module_file: Option<String>,
}

impl RustScopes {
    pub(in crate::analyzer) fn child(&self, file: &str, name: &str) -> Option<&str> {
        self.children.get(file)?.get(name).map(String::as_str)
    }

    pub(in crate::analyzer) fn inline(&self, file: &str, name: &str) -> bool {
        self.inline
            .get(file)
            .is_some_and(|modules| modules.contains(name))
    }

    /// The one module that declares this file. A file several crates declare
    /// (a shared `tests/support`) has no single parent.
    pub(in crate::analyzer) fn parent(&self, file: &str) -> Option<&str> {
        let parents = self.parents.get(file)?;
        (parents.len() == 1)
            .then(|| parents.iter().next().map(String::as_str))
            .flatten()
    }

    pub(in crate::analyzer) fn uses(&self, file: &str) -> &[RustUse] {
        self.uses.get(file).map_or(&[], Vec::as_slice)
    }

    /// Whether any `use` in the repository binds this name.
    pub(in crate::analyzer) fn binds(&self, name: &str) -> bool {
        self.bound.contains(name)
    }

    /// The crate root this file's module tree hangs from: the file reached by
    /// following `mod` declarations upward until none declares it.
    pub(in crate::analyzer) fn crate_root(&self, file: &str) -> Option<String> {
        let mut current = file.to_owned();
        let mut seen = BTreeSet::new();
        while let Some(parents) = self.parents.get(&current) {
            if parents.len() != 1 || !seen.insert(current.clone()) {
                return None;
            }
            current.clone_from(parents.iter().next()?);
        }
        Some(current)
    }

    pub(in crate::analyzer) fn extern_crate(&self, name: &str) -> Option<&str> {
        self.crates.get(name).map(String::as_str)
    }
}

/// What each Go file's imports name.
#[derive(Default)]
pub(in crate::analyzer) struct GoScopes {
    /// File -> import name -> the repository package directory it names, or
    /// `None` for a package outside the repository (standard library or a
    /// third-party module).
    pub(super) aliases: BTreeMap<String, BTreeMap<String, Option<String>>>,
    /// File -> repository package directories imported with `.`.
    pub(super) dots: BTreeMap<String, Vec<String>>,
}

/// The package a Go import name refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::analyzer) enum GoPackage<'a> {
    /// A package directory of this repository.
    Repository(&'a str),
    /// The standard library or a third-party module.
    External,
}

impl GoScopes {
    /// What `alias` imports in `file`, when it is one of its import names.
    pub(in crate::analyzer) fn package(&self, file: &str, alias: &str) -> Option<GoPackage<'_>> {
        let directory = self.aliases.get(file)?.get(alias)?;
        Some(
            directory
                .as_deref()
                .map_or(GoPackage::External, GoPackage::Repository),
        )
    }

    pub(in crate::analyzer) fn dot_imports(&self, file: &str) -> &[String] {
        self.dots.get(file).map_or(&[], Vec::as_slice)
    }

    /// Every repository package directory this file imports, named or `.`.
    pub(in crate::analyzer) fn repository_imports(&self, file: &str) -> BTreeSet<&str> {
        self.aliases
            .get(file)
            .into_iter()
            .flat_map(BTreeMap::values)
            .flatten()
            .chain(self.dot_imports(file))
            .map(String::as_str)
            .collect()
    }
}
