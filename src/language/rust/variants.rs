//! Items declared more than once in one module under `#[cfg]`.
//!
//! Rust rejects two items of one name in one namespace of a module, unless
//! conditional compilation removes all but one of them. So when every
//! declaration of a name carries a `#[cfg(..)]` attribute (`changes` under
//! `feature = "git"` and again under `not(feature = "git")`), they are one
//! item in alternative builds. A reference to that name reaches whichever one
//! the build compiles, so the analyzer binds it to every variant rather than
//! leaving it unresolved as an ambiguity. Methods are left alone: two trait
//! impls of one type may each define a method of the same name.

use super::syntax::source_span;
use crate::language::SymbolLocator;
use std::collections::BTreeMap;
use syn::spanned::Spanned;
use weavatrix_graph::NodeKind;

/// Every group of two or more conditional declarations of one module item,
/// in source order, as the locators the collector gives their symbols.
pub(super) fn conditional_variants(path: &str, file: &syn::File) -> Vec<Vec<SymbolLocator>> {
    let mut groups = Vec::new();
    collect(path, &file.items, &mut groups);
    groups
}

fn collect(path: &str, items: &[syn::Item], groups: &mut Vec<Vec<SymbolLocator>>) {
    // (namespace, name) -> declarations; `None` once one is unconditional.
    let mut declared: BTreeMap<(bool, String), Option<Vec<SymbolLocator>>> = BTreeMap::new();
    for item in items {
        if let syn::Item::Mod(module) = item
            && let Some((_, nested)) = &module.content
        {
            collect(path, nested, groups);
            continue;
        }
        let Some((value_namespace, ident, kind, attributes)) = declaration(item) else {
            continue;
        };
        let mut span = source_span(path, ident.span());
        span.end = source_span(path, item.span()).end;
        let locator = SymbolLocator {
            name: ident.to_string(),
            kind,
            span,
        };
        let entry = declared
            .entry((value_namespace, locator.name.clone()))
            .or_insert_with(|| Some(Vec::new()));
        match (entry.as_mut(), is_conditional(attributes)) {
            (Some(variants), true) => variants.push(locator),
            _ => *entry = None,
        }
    }
    groups.extend(
        declared
            .into_values()
            .flatten()
            .filter(|variants| variants.len() > 1),
    );
}

/// The namespace (value or type), name, kind and attributes of an item the
/// collector records as a symbol.
fn declaration(item: &syn::Item) -> Option<(bool, &syn::Ident, NodeKind, &[syn::Attribute])> {
    Some(match item {
        syn::Item::Fn(item) => (true, &item.sig.ident, NodeKind::Function, &item.attrs),
        syn::Item::Const(item) => (true, &item.ident, NodeKind::Constant, &item.attrs),
        syn::Item::Static(item) => (true, &item.ident, NodeKind::Static, &item.attrs),
        syn::Item::Struct(item) => (false, &item.ident, NodeKind::Struct, &item.attrs),
        syn::Item::Enum(item) => (false, &item.ident, NodeKind::Enum, &item.attrs),
        syn::Item::Trait(item) => (false, &item.ident, NodeKind::Trait, &item.attrs),
        syn::Item::Type(item) => (false, &item.ident, NodeKind::TypeAlias, &item.attrs),
        _ => return None,
    })
}

fn is_conditional(attributes: &[syn::Attribute]) -> bool {
    attributes
        .iter()
        .any(|attribute| attribute.path().is_ident("cfg"))
}
