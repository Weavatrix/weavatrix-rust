use super::http_literal::{ClientUrl, Segment};

pub(super) fn route_query(route: &str) -> &str {
    let boundary = route
        .char_indices()
        .find(|(_, character)| matches!(character, ':' | '{' | '$' | '*'))
        .map_or(route.len(), |(index, _)| index);
    let prefix = &route[..boundary];
    prefix.trim_end_matches('/').rsplit_once('/').map_or_else(
        || prefix.trim_end_matches('/'),
        |(_, tail)| {
            if tail.is_empty() {
                prefix.trim_end_matches('/')
            } else {
                prefix
            }
        },
    )
}

/// How a client URL proved a route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UrlMatch {
    /// Every path segment is literal text.
    ExactLiteral,
    /// Literal path behind a computed base URL such as `${BASE}/api/orders`.
    TemplatePrefix,
    /// A computed segment stands where the route declares a parameter.
    TemplateParam,
}

impl UrlMatch {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::ExactLiteral => "EXACT_LITERAL",
            Self::TemplatePrefix => "TEMPLATE_PREFIX",
            Self::TemplateParam => "TEMPLATE_PARAM",
        }
    }
}

/// Whether the client URL names `route` segment by segment, and how. A
/// route parameter takes any one segment; a static route segment needs the
/// same literal text, never a computed value.
pub(super) fn match_route(url: &ClientUrl, route: &str) -> Option<UrlMatch> {
    let expected = route
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>();
    let mut dynamic = false;
    for (position, wanted) in expected.iter().enumerate() {
        if wanted.starts_with('*') {
            dynamic |= url
                .segments
                .iter()
                .skip(position)
                .any(|segment| *segment == Segment::Dynamic);
            return Some(kind(url.base_prefix, dynamic));
        }
        let actual = url.segments.get(position)?;
        if is_parameter(wanted) {
            dynamic |= *actual == Segment::Dynamic;
            continue;
        }
        match actual {
            Segment::Static(text) if text == wanted => {}
            _ => return None,
        }
    }
    (url.segments.len() == expected.len()).then(|| kind(url.base_prefix, dynamic))
}

const fn kind(base_prefix: bool, dynamic: bool) -> UrlMatch {
    if dynamic {
        UrlMatch::TemplateParam
    } else if base_prefix {
        UrlMatch::TemplatePrefix
    } else {
        UrlMatch::ExactLiteral
    }
}

fn is_parameter(segment: &str) -> bool {
    segment.starts_with([':', '{', '[', '<']) || segment.contains('$')
}

/// Nominates a source line for a route: a cheap text filter only. Proof that
/// a call names the route comes from `match_route` on the parsed URL.
pub(super) fn route_matches(route: &str, line: &str) -> bool {
    if line.contains(route) {
        return true;
    }
    let static_parts = route
        .split('/')
        .filter(|part| {
            !part.is_empty()
                && !part.starts_with(':')
                && !part.starts_with('{')
                && !part.contains('$')
                && *part != "*"
        })
        .collect::<Vec<_>>();
    !static_parts.is_empty() && static_parts.iter().all(|part| line.contains(part))
}

#[cfg(test)]
mod tests {
    use super::{route_matches, route_query};

    #[test]
    fn route_query_keeps_static_prefix() {
        assert_eq!(route_query("/api/orders/:id"), "/api/orders/");
        assert_eq!(route_query("/api/orders"), "/api/orders");
    }

    #[test]
    fn route_matches_literal_and_template_parts() {
        assert!(route_matches("/api/orders", "fetch('/api/orders')"));
        assert!(route_matches(
            "/api/orders/:id",
            "fetch('/api/orders/' + id)"
        ));
    }
}
