//! Which served endpoint a proven client call belongs to.
//!
//! A call is proven against every route whose segments its URL names. Like a
//! router, the binding then prefers the most specific of those routes that
//! accepts the call's method, so `/api/users/me` binds to `GET /api/users/me`
//! and not also to `GET /api/users/:id`. A proven method is a mismatch only
//! when no served endpoint of any matching route accepts it. All of this is
//! decided against every served endpoint, never the filtered or bounded rows.

use super::BTreeMap;
use super::http_evidence::HttpMethodEvidence;
use super::http_route::specificity;
use super::http_selection::HttpEndpoint;

/// Distinct callsites, so a call two route paths both accept counts once.
pub(super) type CallKey = (String, String, u32);

pub(super) struct FoundCall {
    pub(super) client: String,
    pub(super) file: String,
    pub(super) line: u32,
    pub(super) method: HttpMethodEvidence,
    pub(super) url_match: &'static str,
    pub(super) text: String,
}

/// One callsite and every route its URL was proven against, with the match
/// kind for each.
pub(super) struct Candidate<'route> {
    pub(super) call: FoundCall,
    pub(super) routes: Vec<(&'route str, &'static str)>,
}

pub(super) struct Binding {
    /// Served endpoint positions, with the match kind of their route.
    pub(super) targets: Vec<(usize, &'static str)>,
    pub(super) mismatch: bool,
}

/// Groups proven calls by callsite, keeping the routes each one matched.
pub(super) fn collect<'route>(
    found: impl IntoIterator<Item = (&'route str, FoundCall)>,
) -> BTreeMap<CallKey, Candidate<'route>> {
    let mut candidates = BTreeMap::<CallKey, Candidate<'route>>::new();
    for (route, call) in found {
        let key = (call.client.clone(), call.file.clone(), call.line);
        let url_match = call.url_match;
        let routes = &mut candidates
            .entry(key)
            .or_insert_with(|| Candidate {
                call,
                routes: Vec::new(),
            })
            .routes;
        if !routes.iter().any(|(known, _)| *known == route) {
            routes.push((route, url_match));
        }
    }
    candidates
}

pub(super) fn bind(
    candidate: &Candidate<'_>,
    endpoints: &[HttpEndpoint<'_>],
    by_route: &BTreeMap<&str, Vec<usize>>,
) -> Binding {
    let method = candidate.call.method;
    let members = |route: &str| by_route.get(route).map_or(&[][..], Vec::as_slice);
    let accepts = |position: usize| !method.mismatches(&endpoints[position].method);
    let accepting = candidate
        .routes
        .iter()
        .filter(|(route, _)| members(route).iter().any(|position| accepts(*position)))
        .copied()
        .collect::<Vec<_>>();
    let mismatch = accepting.is_empty();
    let pool = if mismatch {
        candidate.routes.clone()
    } else {
        accepting
    };
    let preference = |route: &str| (specificity(route), !route.ends_with('/'));
    let best = pool.iter().map(|(route, _)| preference(route)).min();
    let mut targets = Vec::new();
    for (route, url_match) in &pool {
        if best.as_ref() != Some(&preference(route)) {
            continue;
        }
        for position in members(route) {
            if mismatch || accepts(*position) {
                targets.push((*position, *url_match));
            }
        }
    }
    Binding { targets, mismatch }
}

#[cfg(test)]
mod tests {
    use super::super::http_route::{routes_overlap, specificity};

    #[test]
    fn a_literal_route_outranks_a_parameter_route() {
        assert!(specificity("/api/users/me") < specificity("/api/users/:id"));
        assert!(specificity("/api/users/:id") < specificity("/api/*"));
        assert!(routes_overlap("/api/users/me", "/api/users/:id"));
        assert!(routes_overlap("/api/*", "/api/users/:id"));
        assert!(!routes_overlap("/api/items", "/api/items/:id"));
        assert!(!routes_overlap("/api/users/me", "/api/orders/:id"));
    }
}
