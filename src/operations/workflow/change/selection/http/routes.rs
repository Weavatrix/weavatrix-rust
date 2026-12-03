use super::request::{DYNAMIC, METHODS, Request};
use crate::language::HANDLED_BY;
use crate::operations::{health::is_non_product, transport_contracts::test_route};
use weavatrix_graph::{EdgeKind, Graph, NodeIndex, NodeKind, SourceSpan};

pub(super) struct Route<'graph> {
    pub(super) method: &'graph str,
    pub(super) path: &'graph str,
    pub(super) registrations: Vec<&'graph SourceSpan>,
    pub(super) handlers: Vec<(NodeIndex, &'graph SourceSpan)>,
}

pub(super) fn registered(graph: &Graph) -> Vec<Route<'_>> {
    graph
        .nodes()
        .iter()
        .filter_map(|node| {
            if node.kind != NodeKind::Endpoint {
                return None;
            }
            let (method, path) = node.label.split_once(' ')?;
            if !(METHODS.contains(&method) || matches!(method, "ALL" | "ANY"))
                || !path.starts_with('/')
            {
                return None;
            }
            let index = graph.node_index(node.id.as_str())?;
            let registrations = graph
                .incoming_at(index)
                .filter(|edge| edge.kind == EdgeKind::Exposes)
                .filter_map(|edge| edge.provenance.span.as_ref())
                .filter(|span| !is_non_product(&span.file))
                .collect::<Vec<_>>();
            if registrations.is_empty() {
                return None;
            }
            let handlers = graph
                .outgoing_at(index)
                .filter(|edge| edge.kind.as_str() == HANDLED_BY)
                .filter_map(|edge| {
                    let span = edge.provenance.span.as_ref()?;
                    (registrations.contains(&span))
                        .then(|| {
                            graph
                                .node_index(edge.target.as_str())
                                .map(|handler| (handler, span))
                        })
                        .flatten()
                })
                .collect();
            Some(Route {
                method,
                path,
                registrations,
                handlers,
            })
        })
        .collect()
}

pub(super) fn select<'a, 'graph>(
    routes: &'a [Route<'graph>],
    request: &Request,
    server: Option<&str>,
) -> Option<(&'a Route<'graph>, NodeIndex, &'graph SourceSpan)> {
    let mut candidates = routes
        .iter()
        .filter_map(|route| {
            let exact = route.method == request.method;
            if !exact && !matches!(route.method, "ALL" | "ANY") {
                return None;
            }
            if server.is_some_and(|file| !route.registrations.iter().any(|span| span.file == file))
            {
                return None;
            }
            let (specificity, proven) = test_route(&request.path, route.path, DYNAMIC)?;
            Some(((specificity, !exact), proven, route))
        })
        .collect::<Vec<_>>();
    candidates.sort_by(|(left, ..), (right, ..)| left.cmp(right));
    let (rank, proven, first) = candidates.first()?;
    if !proven
        || first.method != request.method
        || first.path.contains('*')
        || candidates.get(1).is_some_and(|(second, ..)| second == rank)
    {
        return None;
    }
    let mut registrations = first
        .registrations
        .iter()
        .copied()
        .filter(|span| server.is_none_or(|file| span.file == file));
    let site = registrations.next()?;
    if registrations.any(|other| other != site) {
        return None;
    }
    let mut bindings = first.handlers.iter().filter(|(_, span)| *span == site);
    let (handler, _) = bindings.next()?;
    if bindings.any(|(other, _)| other != handler) {
        return None;
    }
    Some((first, *handler, site))
}
