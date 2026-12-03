//! Member calls on a whole imported JavaScript or TypeScript module.

mod route;

pub(in crate::analyzer) use route::resolve_route_handlers;

use super::{PendingReference, Resolution, Scope, single, unique_in_file};
use crate::language::Language;
use std::collections::BTreeSet;
use weavatrix_graph::EdgeKind;

/// `helper.createThing()` where `helper` is the whole module a script file
/// imported - its default export (`import helper from './svc.js'` with
/// `export default { createThing }`), its namespace (`import * as helper`) or
/// its `module.exports` (`const helper = require('./svc')`). The receiver is
/// that local binding itself, written as the root of the member expression
/// (`this.helper.createThing()` names a property, not the import), and the
/// member is the one declaration of that name in the imported file.
pub(super) fn module_member(
    scope: &Scope<'_>,
    item: &PendingReference,
    name: &str,
) -> Option<Resolution> {
    if !matches!(item.language, Language::JavaScript | Language::TypeScript) {
        return None;
    }
    let receiver = item.reference.receiver.as_deref()?;
    let bindings = scope.imports.bindings(&item.source_path, receiver)?;
    let prefer_callable = item.reference.kind == EdgeKind::Calls;
    // The module the specifier names first, then what its barrels forward.
    for forwarded in [false, true] {
        let targets = bindings
            .iter()
            .filter(|binding| binding.forwarded == forwarded)
            .filter(|binding| matches!(binding.imported.as_str(), "default" | "*"))
            .filter_map(|binding| {
                unique_in_file(&binding.path, name, scope.per_file, prefer_callable)
            })
            .filter(|target| *target != item.source)
            .collect::<BTreeSet<_>>();
        if !targets.is_empty() {
            return Some(Resolution::new(
                single(targets.iter())?,
                "resolved through a member of an imported module",
            ));
        }
    }
    None
}
