//! Rust references resolved through the module tree the source declares.
//!
//! `spans::trim_pairs(..)`, `super::change::run(..)`, `crate::a::b::f(..)`,
//! a `use x as y` alias, a `pub use` re-export, and an unambiguous glob all
//! name one item through real `mod` and `use` declarations. A name the file
//! can only see through the standard library or another crate stays
//! unresolved: a repository declaration that merely shares its final segment
//! (`type Result` for every `Result<T, E>`) is not what the source names.

mod modules;

use super::{
    FILE_DETAIL, IMPORT_DETAIL, PendingReference, Resolution, Scope, id_file,
    import_binding_resolution, imported_file_resolution, imported_target, is_kind, single,
};
use crate::language::Language;
use modules::Modules;
use std::collections::BTreeSet;
use weavatrix_graph::{EdgeKind, NodeId};

const MODULE_DETAIL: &str = "resolved through the Rust module path";
const ASSOCIATED_DETAIL: &str = "resolved as an associated function of the named type";
const USE_DETAIL: &str = "resolved through a Rust use declaration";
/// What the standard prelude puts in every module. A bare use of one of
/// these that no local item, `use`, or glob import shadows is the standard
/// library's, whatever an imported repository file happens to declare.
const PRELUDE: &[&str] = &[
    "AsMut",
    "AsRef",
    "Box",
    "Clone",
    "Copy",
    "Default",
    "DoubleEndedIterator",
    "Drop",
    "Eq",
    "Err",
    "ExactSizeIterator",
    "Extend",
    "Fn",
    "FnMut",
    "FnOnce",
    "From",
    "FromIterator",
    "Into",
    "IntoIterator",
    "Iterator",
    "None",
    "Ok",
    "Option",
    "Ord",
    "PartialEq",
    "PartialOrd",
    "Result",
    "Send",
    "Sized",
    "Some",
    "String",
    "Sync",
    "ToOwned",
    "ToString",
    "TryFrom",
    "TryInto",
    "Unpin",
    "Vec",
    "drop",
];

pub(super) fn resolve(
    scope: &Scope<'_>,
    item: &PendingReference,
    name: &str,
) -> Option<Resolution> {
    let qualifier = item
        .reference
        .receiver
        .as_deref()
        .and_then(|receiver| receiver.strip_suffix("::"));
    if let Some(qualifier) = qualifier {
        return path_resolution(scope, item, name, qualifier);
    }
    if item.reference.qualified {
        return self_method_resolution(scope, item, name);
    }
    local(scope, item, name).or_else(|| bare_resolution(scope, item, name))
}

/// The item this file declares under a bare name. A bare name never names a
/// method: `node(..)` is a closure or a free function, and a method needs a
/// receiver or a `Type::` path.
fn local(scope: &Scope<'_>, item: &PendingReference, name: &str) -> Option<Resolution> {
    let calls = item.reference.kind == EdgeKind::Calls;
    let declared = scope.per_file.get(&item.source_path)?.get(name)?;
    let items = declared
        .iter()
        .filter(|id| !is_kind(id, "method"))
        .collect::<Vec<_>>();
    let target = match items.as_slice() {
        [only] => (*only).clone(),
        _ if calls => single(
            items
                .into_iter()
                .filter(|id| is_kind(id, "function") || is_kind(id, "struct")),
        )?,
        _ => return None,
    };
    (target != item.source || calls).then(|| Resolution::new(target, FILE_DETAIL))
}

/// A bare name this file does not define: what a `use` binds it to, else what
/// an unambiguous glob import provides, else - outside the prelude - the
/// exact import binding or the one imported file that defines it.
fn bare_resolution(scope: &Scope<'_>, item: &PendingReference, name: &str) -> Option<Resolution> {
    let modules = Modules::new(scope);
    let file = item.source_path.as_str();
    let calls = item.reference.kind == EdgeKind::Calls;
    let named = modules.uses_named(file, name);
    if !named.is_empty() {
        if let Some(target) = modules.use_item(file, name, calls) {
            return Some(proven(scope, item, target, USE_DETAIL));
        }
        // `use std::io::Result;` names the standard library's `Result`, and
        // no repository file answers its import. A `use` whose first segment
        // the module tree does not know still binds exactly when its import
        // resolved to a repository file (a module tree a macro builds).
        if named.iter().all(|entry| !modules.internal(file, entry)) {
            return import_binding_resolution(item, name, scope).filter(not_method);
        }
        return import_fallback(scope, item, name);
    }
    if let Some(target) = modules.glob_item(file, name, calls) {
        return Some(proven(scope, item, target, USE_DETAIL));
    }
    if PRELUDE.contains(&name) {
        return None;
    }
    import_fallback(scope, item, name)
}

/// What the import edges alone can prove when the module walk cannot finish:
/// lossy `use` facts from the lossless extractor, macro-built modules.
fn import_fallback(scope: &Scope<'_>, item: &PendingReference, name: &str) -> Option<Resolution> {
    import_binding_resolution(item, name, scope)
        .or_else(|| imported_file_resolution(item, name, scope))
        .filter(not_method)
}

fn not_method(found: &Resolution) -> bool {
    !is_kind(&found.target, "method")
}

/// A target the module tree proved, with the detail every other resolver
/// gives the same evidence: the referencing file's own scope, an import of
/// the defining file (the only detail runtime cycles trust), else how the
/// module tree reached it.
fn proven(
    scope: &Scope<'_>,
    item: &PendingReference,
    target: NodeId,
    walk: &'static str,
) -> Resolution {
    let detail = if id_file(&target) == Some(item.source_path.as_str()) {
        FILE_DETAIL
    } else if imported_target(scope, &item.source_path, &target) {
        IMPORT_DETAIL
    } else {
        walk
    };
    Resolution::new(target, detail)
}

/// `a::b::f` with `qualifier` = `a::b`: an item of module `a::b`, or the
/// associated function `f` of the type `a::b` names.
fn path_resolution(
    scope: &Scope<'_>,
    item: &PendingReference,
    name: &str,
    qualifier: &str,
) -> Option<Resolution> {
    let segments = qualifier.split("::").collect::<Vec<_>>();
    let file = item.source_path.as_str();
    let calls = item.reference.kind == EdgeKind::Calls;
    let modules = Modules::new(scope);
    let resolution = if segments == ["Self"] {
        proven(
            scope,
            item,
            modules.self_associated(item, name)?,
            ASSOCIATED_DETAIL,
        )
    } else if let Some(module) = modules.module_path(file, &segments) {
        let target = modules.item_in(&module, name, calls)?;
        Resolution {
            module_path: true,
            ..proven(scope, item, target, MODULE_DETAIL)
        }
    } else {
        let (owner, prefix) = segments.split_last()?;
        let module = if prefix.is_empty() {
            file.to_owned()
        } else {
            modules.module_path(file, prefix)?
        };
        let owner = modules.item_in(&module, owner, false)?;
        proven(
            scope,
            item,
            modules.associated(&owner, name)?,
            ASSOCIATED_DETAIL,
        )
    };
    (resolution.target != item.source || calls).then_some(resolution)
}

/// The one Rust method call whose receiver type is proven by position.
///
/// `values.push(item)` names `Vec::push`, not a free `fn push` that happens to
/// share the name, and this engine does not infer the type of `values`. Inside
/// an impl block `self` is the type being implemented, so `self.step()` binds
/// to a method the same file defines and every other receiver stays
/// unresolved. Only method nodes are eligible: a method call can never name a
/// free function.
fn self_method_resolution(
    scope: &Scope<'_>,
    item: &PendingReference,
    name: &str,
) -> Option<Resolution> {
    if item.reference.receiver.as_deref() != Some("self") {
        return None;
    }
    let defined = scope.per_file.get(&item.source_path)?.get(name)?;
    single(defined.iter().filter(|target| is_kind(target, "method")))
        .map(|target| Resolution::new(target, "resolved as a method on the implementing type"))
}

/// Path calls proven through a module, keyed by where the call starts.
pub(super) fn module_path_calls(
    references: &[PendingReference],
    resolutions: &[Option<Resolution>],
) -> BTreeSet<(NodeId, u32, u32)> {
    references
        .iter()
        .zip(resolutions)
        .filter(|(_, resolution)| resolution.as_ref().is_some_and(|found| found.module_path))
        .map(|(item, _)| {
            let start = &item.reference.span.start;
            (item.source.clone(), start.line, start.column)
        })
        .collect()
}

/// `spans::trim_pairs(..)` also records `spans` as a reference, so a path
/// call that cannot be proven still couples its owner. Once the call resolves
/// through that module, the module reference only restates it.
pub(super) fn restates_module_call(
    item: &PendingReference,
    resolution: &Resolution,
    module_calls: &BTreeSet<(NodeId, u32, u32)>,
) -> bool {
    let start = &item.reference.span.start;
    item.language == Language::Rust
        && item.reference.kind == EdgeKind::References
        && is_kind(&resolution.target, "module")
        && module_calls.contains(&(item.source.clone(), start.line, start.column))
}
