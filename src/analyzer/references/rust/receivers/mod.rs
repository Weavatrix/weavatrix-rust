//! Rust method calls bound through what the source writes about the receiver.
//!
//! The collector spells every receiver as `self`, `name: Type`, `name: _`,
//! `name` or `_` (see `language::rust::receivers`). A method call binds to a
//! repository method in exactly three ways, each with its own detail:
//!
//! - `self.m()` is a method of the type the enclosing impl implements, in any
//!   of its inherent or trait impls;
//! - `state.m()` with `state: &RepositoryState` is that type's method;
//! - any other receiver binds only to the one method of that name in the
//!   repository, only when no well-known standard-library method shares the
//!   name, and only when the method's type is in scope of the calling file.
//!
//! A receiver whose declared type is not a repository type (`values: &mut
//! Vec<u32>`, `graph: &Graph`) never falls back to the last rule: the source
//! says which type it is. Neither does the result of another method call
//! (`state.graph().node(..)`, or `let graph = state.graph();`), which is most
//! often a type of another crate whose methods share repository names. A
//! call through a field (`(self.callback)(x)`) or a qualified-self path is not
//! a method call and stays unresolved.

mod common;

use super::super::{PendingReference, Resolution, Scope, id_file, is_kind, single};
use super::modules::Modules;
use crate::language::Language;
use weavatrix_graph::{Confidence, NodeId};

const SELF_DETAIL: &str = "resolved as a method on the implementing type";
const TYPED_DETAIL: &str = "resolved through the receiver's declared type";
const UNIQUE_DETAIL: &str = "resolved as the only repository method of this name";

pub(super) fn resolve(
    scope: &Scope<'_>,
    item: &PendingReference,
    name: &str,
) -> Option<Resolution> {
    let receiver = item.reference.receiver.as_deref()?;
    let modules = Modules::new(scope);
    match receiver.split_once(": ") {
        _ if receiver == "self" => implementing_type(&modules, item, name),
        Some((_, "Self")) => implementing_type(&modules, item, name),
        Some((_, declared)) => declared_type(&modules, item, name, declared),
        None if receiver.ends_with("()") => None,
        None => only_method(scope, &modules, item, name),
    }
}

fn implementing_type(
    modules: &Modules<'_, '_>,
    item: &PendingReference,
    name: &str,
) -> Option<Resolution> {
    let target = modules.self_associated(item, name)?;
    is_kind(&target, "method").then(|| Resolution::new(target, SELF_DETAIL))
}

/// `Type` or `a::b::Type`, read in the calling file, then its one method.
fn declared_type(
    modules: &Modules<'_, '_>,
    item: &PendingReference,
    name: &str,
    declared: &str,
) -> Option<Resolution> {
    let owner = type_in_scope(modules, &item.source_path, declared)?;
    let target = modules.associated(&owner, name)?;
    Some(Resolution::new(target, TYPED_DETAIL))
}

fn type_in_scope(modules: &Modules<'_, '_>, file: &str, written: &str) -> Option<NodeId> {
    let segments = written.split("::").collect::<Vec<_>>();
    let (last, prefix) = segments.split_last()?;
    let module = if prefix.is_empty() {
        file.to_owned()
    } else {
        modules.module_path(file, prefix)?
    };
    modules.item_in(&module, last, false)
}

/// The one repository method of this name, when its type is one the calling
/// file can name: declared there, or brought in by a `use` or a glob.
fn only_method(
    scope: &Scope<'_>,
    modules: &Modules<'_, '_>,
    item: &PendingReference,
    name: &str,
) -> Option<Resolution> {
    if common::is_common(name) {
        return None;
    }
    let methods = scope.symbols.get(&Language::Rust)?.get(name)?;
    let target = single(methods.iter().filter(|id| is_kind(id, "method")))?;
    let type_name = scope.owners.get(&target)?;
    let defining_file = id_file(&target)?;
    let owner = modules.item_in(defining_file, type_name, false)?;
    if modules
        .item_in(&item.source_path, type_name, false)
        .as_ref()
        != Some(&owner)
    {
        return None;
    }
    Some(Resolution {
        confidence: Confidence::Medium,
        ..Resolution::new(target, UNIQUE_DETAIL)
    })
}
