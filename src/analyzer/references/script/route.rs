use super::super::{
    PendingReference, Scope, import_binding_resolution, in_file, is_kind, single, unique_in_file,
};
use crate::language::HANDLED_BY;
use crate::model::Result;
use std::collections::BTreeSet;
use weavatrix_graph::{Confidence, Edge, EdgeKind, EvidenceKind, GraphBuilder, Provenance};

/// A route table binds exactly the name written in its method value. A
/// default import is resolved through its exported object, including aliases.
pub(in crate::analyzer) fn resolve_route_handlers(
    graph: &mut GraphBuilder,
    scope: &Scope<'_>,
    members: &std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
    handlers: Vec<PendingReference>,
) -> Result<()> {
    for item in handlers {
        let name = &item.reference.name;
        let target = if let Some(receiver) = item.reference.receiver.as_deref() {
            let bindings = scope.imports.bindings(&item.source_path, receiver);
            let candidates = bindings
                .into_iter()
                .flatten()
                .filter(|binding| !binding.forwarded && binding.imported == "default")
                .filter_map(|binding| {
                    let local = members.get(&binding.path)?.get(name)?;
                    unique_in_file(&binding.path, local, scope.per_file, true)
                })
                .collect::<BTreeSet<_>>();
            single(candidates.iter())
        } else {
            in_file(scope, &item, name)
                .or_else(|| import_binding_resolution(&item, name, scope))
                .map(|resolution| resolution.target)
        };
        if let Some(target) = target
            && ["function", "method", "constant", "variable"]
                .iter()
                .any(|kind| is_kind(&target, kind))
        {
            let provenance =
                Provenance::new(item.extractor, EvidenceKind::Resolved, Confidence::High)?
                    .with_span(item.reference.span)
                    .with_detail("resolved from the route table's method value");
            graph.add_edge(Edge::new(
                item.source,
                target,
                EdgeKind::Custom(HANDLED_BY.to_owned()),
                provenance,
            ))?;
        }
    }
    Ok(())
}
