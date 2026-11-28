use super::syntax::scoped_use_target;
use crate::language::{FileFacts, SymbolLocator};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct ModuleScope {
    inline: Vec<String>,
    /// The inline modules entered, as a `mod` declaration target spells them:
    /// `name`, or `name=dir` under a `#[path = "dir"]` attribute.
    declared: Vec<String>,
    path_modules: BTreeMap<String, String>,
}

impl ModuleScope {
    pub(super) fn for_file(file: &syn::File) -> Self {
        let path_modules = file
            .items
            .iter()
            .filter_map(|item| match item {
                syn::Item::Mod(module) if module.content.is_none() => module_path(module),
                _ => None,
            })
            .collect();
        Self {
            inline: Vec::new(),
            declared: Vec::new(),
            path_modules,
        }
    }

    pub(super) fn enter(&mut self, module: &syn::ItemMod) {
        let name = module.ident.to_string();
        self.declared.push(declared_segment(&name, module));
        self.inline.push(name);
    }

    pub(super) fn leave(&mut self) {
        self.inline.pop();
        self.declared.pop();
    }

    pub(super) fn target(&self, target: &str) -> String {
        let scoped = scoped_use_target(target, &self.inline);
        if !self.inline.is_empty() {
            return scoped;
        }
        let local = scoped.strip_prefix("self::").unwrap_or(&scoped);
        let alias = local.split("::").next().unwrap_or(local);
        self.path_modules.get(alias).cloned().unwrap_or(scoped)
    }

    /// A path written inside inline modules, made relative to the file the
    /// way `use` targets are. `#[path]` aliases are left as written: a call
    /// through one is resolved by the module it declares.
    pub(super) fn scoped(&self, path: &str) -> String {
        scoped_use_target(path, &self.inline)
    }

    /// The target of a `mod name;` declaration. At file level it is
    /// `self::name`, or the `#[path]` file relative to this file's directory.
    /// Inside inline modules it is `self::` followed by each enclosing module
    /// and then the declared one, each written `name` or `name=path` when a
    /// `#[path]` attribute moves it: the module tree resolves those against
    /// directories only it knows.
    pub(super) fn declared_target(&self, module: &syn::ItemMod) -> String {
        let name = module.ident.to_string();
        if self.declared.is_empty() {
            return match module_path(module) {
                Some((_, relative)) => relative,
                None => format!("self::{name}"),
            };
        }
        format!(
            "self::{}::{}",
            self.declared.join("::"),
            declared_segment(&name, module)
        )
    }
}

fn declared_segment(name: &str, module: &syn::ItemMod) -> String {
    match path_attribute(module) {
        Some(path) => format!("{name}={path}"),
        None => name.to_owned(),
    }
}

/// The `#[path = "..."]` value; `#[cfg_attr(.., path = ..)]` is not read.
fn path_attribute(module: &syn::ItemMod) -> Option<String> {
    module.attrs.iter().find_map(|attribute| {
        if !attribute.path().is_ident("path") {
            return None;
        }
        let syn::Meta::NameValue(meta) = &attribute.meta else {
            return None;
        };
        let syn::Expr::Lit(literal) = &meta.value else {
            return None;
        };
        let syn::Lit::Str(path) = &literal.lit else {
            return None;
        };
        Some(path.value())
    })
}

fn module_path(module: &syn::ItemMod) -> Option<(String, String)> {
    let path = path_attribute(module)?;
    let relative = if path.starts_with(['.', '/']) {
        path
    } else {
        format!("./{path}")
    };
    Some((module.ident.to_string(), relative))
}

#[derive(Clone, Default)]
pub(super) struct OwnerScope {
    pub(super) symbol: Option<SymbolLocator>,
    pub(super) type_name: Option<String>,
}

pub(super) enum OwnerUpdate {
    Symbol(SymbolLocator),
    Type(String),
}

impl OwnerScope {
    pub(super) fn apply(&mut self, update: OwnerUpdate) -> Self {
        let previous = self.clone();
        match update {
            OwnerUpdate::Symbol(owner) => self.symbol = Some(owner),
            OwnerUpdate::Type(owner) => self.type_name = Some(owner),
        }
        previous
    }
}

pub(super) fn sort_facts(facts: &mut FileFacts) {
    facts
        .symbols
        .sort_by(|left, right| left.span.cmp(&right.span));
    facts
        .references
        .sort_by(|left, right| left.span.cmp(&right.span));
    facts
        .imports
        .sort_by(|left, right| left.span.cmp(&right.span));
}
