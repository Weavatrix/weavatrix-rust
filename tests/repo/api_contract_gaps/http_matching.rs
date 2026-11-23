use super::{contract, lines, pair, trace};
use blazingly_json::json;

/// api-build-ci-6: a URL template with `${...}` is a real call site.
#[test]
fn template_literal_urls_are_proven_callsites() {
    let (backend, client) = pair();
    let report = trace(&backend, &client, &json!({})).unwrap();
    let post = contract(&report, "http:POST:/api/orders").expect("POST row");
    let row = post["callsites"]
        .as_array()
        .unwrap()
        .iter()
        .find(|callsite| callsite["line"] == 4)
        .unwrap_or_else(|| panic!("`${{BASE}}/api/orders` POST call: {report}"));
    assert_eq!(row["match"], "TEMPLATE_PREFIX", "{report}");
    assert_eq!(row["method_mismatch"], false, "{report}");

    let delete = contract(&report, "http:DELETE:/api/orders/:id").expect("DELETE row");
    assert!(lines(delete).contains(&5), "/api/orders/${{id}}: {report}");
    assert!(
        lines(delete).contains(&10),
        "a template on the line after its call: {report}"
    );
    assert!(
        delete["callsites"]
            .as_array()
            .unwrap()
            .iter()
            .all(|callsite| callsite["match"] == "TEMPLATE_PARAM"),
        "{report}"
    );
    let health = contract(&report, "http:GET:/api/health").expect("health row");
    assert_eq!(lines(health), vec![9], "{report}");
    assert_eq!(report["http"]["status"], "COMPLETE", "{report}");
}

/// api-build-ci-7: routes match segment by segment, and a method mismatch
/// needs every endpoint of the path to refuse the method.
#[test]
fn segment_matching_binds_calls_to_the_right_endpoints() {
    let (backend, client) = pair();
    let report = trace(&backend, &client, &json!({})).unwrap();
    assert_eq!(report["http"]["totals"]["method_mismatches"], 1, "{report}");
    assert_eq!(
        report["verdict"]["code"], "HTTP_METHOD_MISMATCH",
        "{report}"
    );

    let get = contract(&report, "http:GET:/api/orders").expect("GET row");
    let get_lines = lines(get);
    assert!(get_lines.contains(&3), "{report}");
    assert!(!get_lines.contains(&6), "concatenated /:id call: {report}");
    assert!(!get_lines.contains(&8), "/api/orders-archive: {report}");

    let post = contract(&report, "http:POST:/api/orders").expect("POST row");
    assert!(
        !lines(post).contains(&3),
        "a correct GET is not a POST mismatch: {report}"
    );
    let put = post["callsites"]
        .as_array()
        .unwrap()
        .iter()
        .find(|callsite| callsite["line"] == 7)
        .expect("the PUT call is the one real mismatch");
    assert_eq!(put["method_mismatch"], true);

    let by_id = contract(&report, "http:GET:/api/orders/:id").expect("GET :id row");
    assert_eq!(lines(by_id), vec![6], "{report}");
    let delete = contract(&report, "http:DELETE:/api/orders/:id").expect("DELETE row");
    assert!(
        !lines(delete).contains(&6),
        "a GET with a matching GET endpoint is not a DELETE mismatch: {report}"
    );
    let all_lines = report["http"]["contracts"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(lines)
        .collect::<Vec<_>>();
    assert!(!all_lines.contains(&8), "{report}");
}
