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
    /// A route parameter or wildcard took a client segment, computed or
    /// literal: `/api/users/me` against `/api/users/:id` is not an exact
    /// literal match.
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
    for (position, wanted) in expected.iter().enumerate() {
        if wanted.starts_with('*') {
            return Some(UrlMatch::TemplateParam);
        }
        let actual = url.segments.get(position)?;
        if is_parameter(wanted) {
            continue;
        }
        match actual {
            Segment::Static(text) if text == wanted => {}
            _ => return None,
        }
    }
    let parameter = expected.iter().any(|segment| is_parameter(segment));
    let slash_matches = route == "/" || !route.ends_with('/') || url.trailing_slash;
    (slash_matches && url.segments.len() == expected.len()).then_some(if parameter {
        UrlMatch::TemplateParam
    } else if url.base_prefix {
        UrlMatch::TemplatePrefix
    } else {
        UrlMatch::ExactLiteral
    })
}

fn is_parameter(segment: &str) -> bool {
    segment.starts_with([':', '{', '[', '<']) || segment.contains('$')
}

/// Route precedence and whether an unknown single segment would need to
/// equal a particular literal. A possible literal match can shadow a proven
/// parameter match, so the caller must consider both.
pub(in crate::operations) fn test_route(
    path: &str,
    route: &str,
    dynamic: char,
) -> Option<(Vec<u8>, bool)> {
    if path.ends_with('/') != route.ends_with('/') {
        return None;
    }
    let mut literals = route.split('/').filter(|segment| !segment.is_empty());
    let mut proven = route.split('/').all(|segment| {
        if !is_parameter(segment) {
            return true;
        }
        let name = segment.strip_prefix(':').or_else(|| {
            segment
                .strip_prefix('{')
                .and_then(|value| value.strip_suffix('}'))
        });
        name.is_some_and(|name| {
            !name.is_empty()
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        })
    });
    let segments = path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(|segment| {
            let expected = literals.next();
            if !segment.starts_with(dynamic) {
                return Segment::Static(segment.to_owned());
            }
            if let Some(literal) =
                expected.filter(|part| !is_parameter(part) && !part.starts_with('*'))
            {
                proven = false;
                return Segment::Static(literal.to_owned());
            }
            Segment::Dynamic
        })
        .collect();
    let url = ClientUrl {
        base_prefix: false,
        segments,
        trailing_slash: path.ends_with('/'),
    };
    match_route(&url, route)?;
    Some((specificity(route), proven))
}

/// Router precedence key: per segment, a literal (0) beats a parameter (1),
/// which beats a wildcard (2). Among routes that all accept one URL, the
/// smallest key is the route a router picks.
pub(super) fn specificity(route: &str) -> Vec<u8> {
    route
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(|segment| {
            if segment.starts_with('*') {
                2
            } else {
                u8::from(is_parameter(segment))
            }
        })
        .collect()
}

/// Whether one client URL could match both routes, so the two compete for
/// its calls and its method.
pub(super) fn routes_overlap(left: &str, right: &str) -> bool {
    let mut left = left.split('/').filter(|segment| !segment.is_empty());
    let mut right = right.split('/').filter(|segment| !segment.is_empty());
    loop {
        match (left.next(), right.next()) {
            (None, None) => return true,
            (Some(a), _) if a.starts_with('*') => return true,
            (_, Some(b)) if b.starts_with('*') => return true,
            (Some(a), Some(b)) if a == b || is_parameter(a) || is_parameter(b) => {}
            _ => return false,
        }
    }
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
