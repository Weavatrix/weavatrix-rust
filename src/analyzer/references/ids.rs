//! Reading symbol ids and the small set helpers every resolver shares.

use super::Scope;
use weavatrix_graph::NodeId;

/// The one item an iterator yields, if it yields exactly one.
pub(super) fn single<'a>(mut items: impl Iterator<Item = &'a NodeId>) -> Option<NodeId> {
    let only = items.next()?;
    items.next().is_none().then(|| only.clone())
}

/// Whether a symbol id (`symbol:{file}#{kind}:{name}@{line}:{column}`) names
/// a declaration of this kind.
pub(super) fn is_kind(id: &NodeId, kind: &str) -> bool {
    id.as_str()
        .rsplit_once('#')
        .and_then(|(_, rest)| rest.strip_prefix(kind))
        .is_some_and(|rest| rest.starts_with(':'))
}

/// The repository file a symbol id is declared in.
pub(super) fn id_file(id: &NodeId) -> Option<&str> {
    Some(id.as_str().strip_prefix("symbol:")?.rsplit_once('#')?.0)
}

/// Whether the target lives in a file the referencing file imports.
pub(super) fn imported_target(scope: &Scope<'_>, source: &str, target: &NodeId) -> bool {
    id_file(target).is_some_and(|file| {
        scope
            .imports
            .files(source)
            .is_some_and(|files| files.contains(file))
    })
}
