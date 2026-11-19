//! The Rust module-tree walk. A module is the file it lives in; an inline
//! module shares its file's scope.
//!
//! Every lookup is remembered for the one reference being resolved, and a
//! lookup that is still in progress answers `None`. A parent that does
//! `pub use child::*` while each child does `use super::*` is a cycle: the
//! walk visits each module once per name instead of once per path through
//! the cycle.

use super::super::{PendingReference, Scope, id_file, is_kind, single};
use crate::analyzer::imports::{RustScopes, RustUse};
use crate::language::Language;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::hash::Hash;
use weavatrix_graph::NodeId;

/// Kinds whose associated functions a `Type::name` path can call.
const TYPE_KINDS: [&str; 4] = ["struct", "enum", "trait", "type_alias"];

pub(super) struct Modules<'s, 'a> {
    scope: &'s Scope<'a>,
    rust: &'a RustScopes,
    /// `(module, name, prefer callable)` -> the item `name` names there.
    items: RefCell<HashMap<(String, String, bool), Option<NodeId>>>,
    /// `(module, name)` -> the module `name` names there.
    modules: RefCell<HashMap<(String, String), Option<String>>>,
    /// Module -> the repository modules it glob-imports.
    globs: RefCell<HashMap<String, Option<Vec<String>>>>,
}

impl<'s, 'a> Modules<'s, 'a> {
    pub(super) fn new(scope: &'s Scope<'a>) -> Self {
        let imports: &'a _ = scope.imports;
        Self {
            scope,
            rust: imports.rust(),
            items: RefCell::default(),
            modules: RefCell::default(),
            globs: RefCell::default(),
        }
    }

    pub(super) fn module_path(&self, file: &str, segments: &[&str]) -> Option<String> {
        let (first, following) = segments.split_first()?;
        let mut module = match *first {
            "crate" => self.rust.crate_root(file)?,
            "self" => file.to_owned(),
            "super" => self.rust.parent(file)?.to_owned(),
            name => self
                .child_module(file, name)
                .or_else(|| self.rust.extern_crate(name).map(str::to_owned))?,
        };
        for segment in following {
            module = match *segment {
                "super" => self.rust.parent(&module)?.to_owned(),
                "self" => module,
                name => self.child_module(&module, name)?,
            };
        }
        Some(module)
    }

    /// `name` seen as a module from inside `module`: a declared child, an
    /// inline module, or a module a `use` or glob import brings into scope.
    fn child_module(&self, module: &str, name: &str) -> Option<String> {
        if let Some(child) = self.rust.child(module, name) {
            return Some(child.to_owned());
        }
        if self.rust.inline(module, name) {
            return Some(module.to_owned());
        }
        memo(&self.modules, (module.to_owned(), name.to_owned()), || {
            self.rust
                .uses(module)
                .iter()
                .filter(|entry| entry.local == name)
                .find_map(|entry| self.use_module(module, entry))
                .or_else(|| {
                    self.globs(module)
                        .iter()
                        .find_map(|glob| self.rust.child(glob, name).map(str::to_owned))
                })
        })
    }

    /// The module a `use` entry names, when it names one.
    fn use_module(&self, module: &str, entry: &RustUse) -> Option<String> {
        match (&entry.module_file, entry.path.as_slice()) {
            (Some(file), [item]) => self.rust.child(file, item).map(str::to_owned),
            (Some(file), _) => Some(file.clone()),
            (None, _) => self.module_path(module, &segments(entry)),
        }
    }

    /// Whether any item can answer to `name`: a Rust declaration of that name
    /// or a `use` that binds it. `Vec`, `Some` and `Ok` usually have neither,
    /// so their lookups end before the walk starts.
    fn nameable(&self, name: &str) -> bool {
        self.rust.binds(name)
            || self
                .scope
                .symbols
                .get(&Language::Rust)
                .is_some_and(|symbols| symbols.contains_key(name))
    }

    /// The item `name` names inside `module`: declared there, bound by one of
    /// its `use` declarations, or provided by exactly one glob import.
    pub(super) fn item_in(&self, module: &str, name: &str, calls: bool) -> Option<NodeId> {
        if !self.nameable(name) {
            return None;
        }
        let key = (module.to_owned(), name.to_owned(), calls);
        memo(&self.items, key, || {
            self.declared(module, name, calls).or_else(|| {
                // An explicit `use` shadows every glob, even when it cannot
                // be followed.
                if self.uses_named(module, name).is_empty() {
                    self.glob_item(module, name, calls)
                } else {
                    self.use_item(module, name, calls)
                }
            })
        })
    }

    /// A module path never names a method, and a call prefers the one
    /// callable among same-named items.
    fn declared(&self, module: &str, name: &str, calls: bool) -> Option<NodeId> {
        let ids = self.scope.per_file.get(module)?.get(name)?;
        let items = ids
            .iter()
            .filter(|id| !is_kind(id, "method") && !is_kind(id, "module"))
            .collect::<Vec<_>>();
        if let [only] = items.as_slice() {
            return Some((*only).clone());
        }
        if !calls {
            return None;
        }
        single(
            items
                .into_iter()
                .filter(|id| is_kind(id, "function") || is_kind(id, "struct")),
        )
    }

    pub(super) fn uses_named(&self, module: &str, name: &str) -> Vec<&'a RustUse> {
        self.rust
            .uses(module)
            .iter()
            .filter(|entry| entry.local == name)
            .collect()
    }

    pub(super) fn use_item(&self, module: &str, name: &str, calls: bool) -> Option<NodeId> {
        let found = self
            .uses_named(module, name)
            .into_iter()
            .filter_map(|entry| {
                let (last, prefix) = entry.path.split_last()?;
                let target = match &entry.module_file {
                    Some(file) => file.clone(),
                    None if prefix.is_empty() => return None,
                    None => {
                        let prefix = prefix.iter().map(String::as_str).collect::<Vec<_>>();
                        self.module_path(module, &prefix)?
                    }
                };
                self.item_in(&target, last, calls)
            })
            .collect::<BTreeSet<_>>();
        single(found.iter())
    }

    pub(super) fn glob_item(&self, module: &str, name: &str, calls: bool) -> Option<NodeId> {
        if !self.nameable(name) {
            return None;
        }
        let found = self
            .globs(module)
            .iter()
            .filter_map(|glob| self.item_in(glob, name, calls))
            .collect::<BTreeSet<_>>();
        single(found.iter())
    }

    /// Repository modules this module glob-imports, other than itself.
    fn globs(&self, module: &str) -> Vec<String> {
        memo(&self.globs, module.to_owned(), || {
            Some(
                self.rust
                    .uses(module)
                    .iter()
                    .filter(|entry| entry.local == "*")
                    .filter_map(|entry| match &entry.module_file {
                        Some(file) => Some(file.clone()),
                        None => self.module_path(module, &segments(entry)),
                    })
                    .filter(|glob| glob != module)
                    .collect(),
            )
        })
        .unwrap_or_default()
    }

    /// Whether a `use` path starts inside this repository.
    pub(super) fn internal(&self, file: &str, entry: &RustUse) -> bool {
        entry.module_file.is_some()
            || entry.path.first().is_some_and(|first| {
                matches!(first.as_str(), "crate" | "self" | "super")
                    || self.rust.child(file, first).is_some()
                    || self.rust.inline(file, first)
                    || self.rust.extern_crate(first).is_some()
            })
    }

    /// `Self::name` inside an impl: the impl's own method in this file, else
    /// the associated function of the type the impl names.
    pub(super) fn self_associated(&self, item: &PendingReference, name: &str) -> Option<NodeId> {
        let owner = self.scope.owners.get(&item.source)?;
        let local = self
            .scope
            .per_file
            .get(&item.source_path)
            .and_then(|names| names.get(name))
            .into_iter()
            .flatten()
            .filter(|id| is_kind(id, "method") && self.scope.owners.get(*id) == Some(owner));
        if let Some(found) = single(local) {
            return Some(found);
        }
        let owner = self.item_in(&item.source_path, owner, false)?;
        self.associated(&owner, name)
    }

    /// The one method `name` of exactly this type: an impl whose self type,
    /// read in the impl's own file, is the type the path resolved to. A
    /// same-named type elsewhere, or a method only a derive provides, is not
    /// it.
    pub(super) fn associated(&self, owner: &NodeId, name: &str) -> Option<NodeId> {
        if !TYPE_KINDS.iter().any(|kind| is_kind(owner, kind)) {
            return None;
        }
        let type_name = owner.as_str().rsplit_once('@')?.0.rsplit_once(':')?.1;
        let methods = self.scope.symbols.get(&Language::Rust)?.get(name)?;
        single(methods.iter().filter(|id| {
            is_kind(id, "method")
                && self.scope.owners.get(*id).map(String::as_str) == Some(type_name)
                && id_file(id).is_some_and(|file| {
                    self.item_in(file, type_name, false).as_ref() == Some(owner)
                })
        }))
    }
}

/// A memoized lookup that answers `None` while it is still in progress.
fn memo<K: Eq + Hash + Clone, V: Clone>(
    cache: &RefCell<HashMap<K, Option<V>>>,
    key: K,
    compute: impl FnOnce() -> Option<V>,
) -> Option<V> {
    if let Some(known) = cache.borrow().get(&key) {
        return known.clone();
    }
    cache.borrow_mut().insert(key.clone(), None);
    let found = compute();
    cache.borrow_mut().insert(key, found.clone());
    found
}

fn segments(entry: &RustUse) -> Vec<&str> {
    entry.path.iter().map(String::as_str).collect()
}
