use super::super::http_evidence::{HttpMethodEvidence, ProvenCallsite, find_proven_callsite};
use super::*;

fn proven(source: &str, route: &str, line: u32) -> ProvenCallsite {
    find_proven_callsite(source, Language::JavaScript, route, line)
        .expect("expected proven HTTP callsite")
}

#[test]
fn whitespace_insensitive_method_literals() {
    for source in [
        "fetch('/api/orders', {method: 'POST'})",
        "fetch('/api/orders', {method:'POST'})",
        "fetch('/api/orders', {method: \"POST\"})",
        "fetch('/api/orders', {\n  method:'POST'\n})",
    ] {
        let line = source
            .lines()
            .enumerate()
            .find(|(_, text)| text.contains("/api/orders"))
            .map(|(index, _)| u32::try_from(index + 1).unwrap())
            .unwrap();
        let call = proven(source, "/api/orders", line);
        assert_eq!(call.method, HttpMethodEvidence::Proven("POST"), "{source}");
    }
}

#[test]
fn comment_and_bare_string_are_not_proven_calls() {
    assert!(
        find_proven_callsite(
            "// TODO: POST /api/orders\n",
            Language::JavaScript,
            "/api/orders",
            1
        )
        .is_none()
    );
    assert!(
        find_proven_callsite(
            "const path = '/api/orders';\n",
            Language::JavaScript,
            "/api/orders",
            1
        )
        .is_none()
    );
}

#[test]
fn dynamic_options_are_unresolved_not_get() {
    let call = proven("fetch('/api/orders', options);\n", "/api/orders", 1);
    assert_eq!(call.method, HttpMethodEvidence::Unresolved);
    assert!(!call.method.mismatches("POST"));
}

#[test]
fn fetch_without_options_defaults_to_get() {
    let call = proven("fetch('/api/orders');\n", "/api/orders", 1);
    assert_eq!(call.method, HttpMethodEvidence::Proven("GET"));
}

#[test]
fn template_and_concatenated_urls_match_segment_by_segment() {
    use super::super::http_route::UrlMatch;
    let base = proven(
        "fetch(`${BASE}/api/orders`, {method: 'POST'});\n",
        "/api/orders",
        1,
    );
    assert_eq!(base.url_match, UrlMatch::TemplatePrefix);
    assert_eq!(base.method, HttpMethodEvidence::Proven("POST"));
    let param = proven("fetch(`/api/orders/${id}`);\n", "/api/orders/:id", 1);
    assert_eq!(param.url_match, UrlMatch::TemplateParam);
    let concat = "axios.get(BASE + '/api/orders/' + id);\n";
    assert_eq!(
        proven(concat, "/api/orders/:id", 1).url_match,
        UrlMatch::TemplateParam
    );
    let absolute = "fetch('https://api.example.com/api/orders?page=2');\n";
    assert_eq!(
        proven(absolute, "/api/orders", 1).url_match,
        UrlMatch::ExactLiteral
    );
    for (source, route) in [
        (concat, "/api/orders"),
        ("axios.get('/api/orders-archive');\n", "/api/orders"),
        ("axios.get('/api/orders/7/items');\n", "/api/orders/:id"),
        ("fetch(`/api/${resource}`);\n", "/api/orders"),
        ("fetch(`${base}api/orders`);\n", "/api/orders"),
    ] {
        assert!(
            find_proven_callsite(source, Language::JavaScript, route, 1).is_none(),
            "{source} must not prove {route}"
        );
    }
}

#[test]
fn spaced_method_still_resolves_post() {
    let call = proven(
        "fetch('/api/orders', { method: 'POST' });\n",
        "/api/orders",
        1,
    );
    assert_eq!(call.method, HttpMethodEvidence::Proven("POST"));
}
