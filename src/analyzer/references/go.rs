//! Go references resolved through package scope.
//!
//! `fmt.Errorf`, `json.Marshal`, `time.Now` and `errors.Is` name packages
//! outside the repository, so no repository method that shares the final
//! segment is their target. A call through a repository package's import name
//! binds only inside that package's directory. A value receiver (`t.Errorf`,
//! `mu.Lock`) has a type this engine does not infer, so it binds only to a
//! method the referencing file declares, else to the one method of that name
//! its own package declares, else to the one the repository packages it
//! imports declare. A bare name is the file's, its package's, or a
//! dot-imported package's - never the repository's.

use super::{
    IMPORT_DETAIL, PendingReference, Resolution, Scope, imported_target, in_file, is_kind,
};
use crate::analyzer::imports::GoPackage;
use crate::language::Language;
use weavatrix_graph::{EdgeKind, NodeId};

const PACKAGE_DETAIL: &str = "resolved in the Go package scope";
const PACKAGE_IMPORT_DETAIL: &str = "resolved through a Go package import";
const PACKAGE_METHOD_DETAIL: &str = "resolved as the one method of this name in the Go package";
const IMPORTED_METHOD_DETAIL: &str =
    "resolved as the one method of this name in the imported Go packages";

pub(super) fn resolve(
    scope: &Scope<'_>,
    item: &PendingReference,
    name: &str,
) -> Option<Resolution> {
    let file = item.source_path.as_str();
    let own_package = file.rsplit_once('/').map_or("", |(directory, _)| directory);
    let calls = item.reference.kind == EdgeKind::Calls;
    if item.reference.qualified {
        let package = item
            .reference
            .receiver
            .as_deref()
            .and_then(|receiver| scope.imports.go().package(file, receiver));
        let directory = match package {
            Some(GoPackage::Repository(directory)) => directory,
            // The standard library or a third-party module: never a repository symbol.
            Some(GoPackage::External) => return None,
            None => {
                return in_file(scope, item, name)
                    .filter(|found| is_kind(&found.target, "method"))
                    .or_else(|| {
                        package_method(scope, &[own_package], name)
                            .map(|target| Resolution::new(target, PACKAGE_METHOD_DETAIL))
                    })
                    .or_else(|| {
                        let imported = scope.imports.go().repository_imports(file);
                        let imported = imported.into_iter().collect::<Vec<_>>();
                        package_method(scope, &imported, name)
                            .map(|target| Resolution::new(target, IMPORTED_METHOD_DETAIL))
                    });
            }
        };
        let target = package_member(scope, directory, name, calls)?;
        let detail = if imported_target(scope, file, &target) {
            IMPORT_DETAIL
        } else {
            PACKAGE_IMPORT_DETAIL
        };
        return Some(Resolution::new(target, detail));
    }
    // A bare name never calls a method: `max(1, 2)` is the builtin even in a
    // file that declares a `max` method.
    if let Some(found) =
        in_file(scope, item, name).filter(|found| !is_kind(&found.target, "method"))
    {
        return Some(found);
    }
    if let Some(target) = package_member(scope, own_package, name, calls)
        .filter(|target| *target != item.source || calls)
    {
        return Some(Resolution::new(target, PACKAGE_DETAIL));
    }
    let mut dotted = scope
        .imports
        .go()
        .dot_imports(file)
        .iter()
        .filter_map(|directory| package_member(scope, directory, name, calls));
    let target = dotted.next()?;
    dotted
        .next()
        .is_none()
        .then(|| Resolution::new(target, PACKAGE_IMPORT_DETAIL))
}

/// The package-level declaration `name` in one package directory. Methods,
/// struct fields and function locals all have an owner and are never package
/// members.
fn package_member(scope: &Scope<'_>, directory: &str, name: &str, calls: bool) -> Option<NodeId> {
    let members = scope
        .symbols
        .get(&Language::Go)?
        .get(name)?
        .iter()
        .filter(|id| !scope.owners.contains_key(*id) && package_of(id) == Some(directory))
        .collect::<Vec<_>>();
    if let [only] = members.as_slice() {
        return Some((*only).clone());
    }
    if !calls {
        return None;
    }
    super::single(
        members
            .into_iter()
            .filter(|id| is_kind(id, "function") || is_kind(id, "struct")),
    )
}

/// The one method named `name` declared in these package directories.
fn package_method(scope: &Scope<'_>, directories: &[&str], name: &str) -> Option<NodeId> {
    super::single(
        scope
            .symbols
            .get(&Language::Go)?
            .get(name)?
            .iter()
            .filter(|id| {
                is_kind(id, "method")
                    && package_of(id).is_some_and(|package| directories.contains(&package))
            }),
    )
}

fn package_of(id: &NodeId) -> Option<&str> {
    let file = super::id_file(id)?;
    Some(file.rsplit_once('/').map_or("", |(directory, _)| directory))
}
