use super::{pair, trace};
use blazingly_json::json;

/// api-build-ci-8: a `max_endpoints` cut is INCOMPLETE with the true total.
#[test]
fn an_endpoint_cap_is_reported_as_incomplete() {
    let (backend, client) = pair();
    let report = trace(&backend, &client, &json!({"max_endpoints": 2})).unwrap();
    let http = &report["http"];
    assert_eq!(http["status"], "INCOMPLETE", "{report}");
    assert_eq!(http["totals"]["endpoints"], 2, "{report}");
    assert_eq!(http["bounds"]["endpoints_total"], 5, "{report}");
    assert_eq!(http["bounds"]["reached"], true, "{report}");
    assert_eq!(report["status"], "INCOMPLETE", "{report}");
    assert_eq!(report["completeness"]["complete"], false, "{report}");
    assert!(
        report["completeness"]["reasons"]
            .as_array()
            .is_some_and(|reasons| reasons.iter().any(|reason| reason
                .as_str()
                .is_some_and(|text| text.contains("max_endpoints")))),
        "{report}"
    );
}

/// api-build-ci-9: unread or mistyped arguments are errors, `page_size` bounds
/// every contract array, and `response_detail` changes the rows.
#[test]
fn the_argument_contract_is_closed_and_page_size_bounds_the_answer() {
    let (backend, client) = pair();
    for (extra, needle) in [
        (json!({"client_names": ["web"]}), "client_names"),
        (json!({"top_n": 1}), "top_n"),
        (
            json!({"client_wrappers": {"api": ["get"]}}),
            "client_wrappers",
        ),
        (json!({"bogus_argument": 1}), "bogus_argument"),
        (json!({"page_size": "x"}), "page_size"),
        (json!({"include_tests": "yes"}), "include_tests"),
        (
            json!({"runtime_config": {"a": 1}}),
            "runtime_evidence_files",
        ),
    ] {
        let error = trace(&backend, &client, &extra).expect_err(&extra.to_string());
        assert!(error.contains(needle), "{extra}: {error}");
    }
    let paged = trace(&backend, &client, &json!({"page_size": 1})).unwrap();
    assert_eq!(paged["evidencePage"]["returned_items"], 1, "{paged}");
    assert_eq!(paged["http"]["contracts"].as_array().unwrap().len(), 1);
    assert_eq!(paged["http"]["contracts_total"], 5, "{paged}");
    assert_eq!(paged["matches"].as_array().unwrap().len(), 1, "{paged}");
    assert_eq!(paged["http"]["totals"]["matches"], 5, "{paged}");

    let compact = &paged["http"]["contracts"][0];
    assert!(compact.get("backend_endpoint").is_none(), "{compact}");
    assert!(compact["callsites"][0].get("text").is_none(), "{compact}");
    let full = trace(
        &backend,
        &client,
        &json!({"page_size": 1, "response_detail": "full"}),
    )
    .unwrap();
    let row = &full["http"]["contracts"][0];
    assert!(row["backend_endpoint"]["id"].as_str().is_some(), "{row}");
    assert!(row["callsites"][0]["text"].as_str().is_some(), "{row}");
}

/// api-build-ci-10: method is upper-cased and exact, path is exact, and a
/// filter that removes everything says so.
#[test]
fn filters_are_exact_and_an_empty_selection_is_explained() {
    let (backend, client) = pair();
    let lower = trace(&backend, &client, &json!({"method": "delete"})).unwrap();
    assert_eq!(lower["http"]["totals"]["endpoints"], 1, "{lower}");
    let prefix = trace(&backend, &client, &json!({"method": "G", "path": "s"})).unwrap();
    assert_eq!(prefix["http"]["totals"]["endpoints"], 0, "{prefix}");
    assert_eq!(prefix["http"]["filters"]["endpoints_before_filters"], 5);
    assert!(
        prefix["http"]["filters"]["note"].as_str().is_some(),
        "{prefix}"
    );
    let exact = trace(&backend, &client, &json!({"path": "/api/orders"})).unwrap();
    assert_eq!(exact["http"]["totals"]["endpoints"], 2, "{exact}");

    let changed = trace(&backend, &client, &json!({"changed_files": ["server.js"]})).unwrap();
    assert_eq!(changed["http"]["totals"]["endpoints"], 5, "{changed}");
    let missing = trace(
        &backend,
        &client,
        &json!({"changed_files": ["does/not/exist.js"]}),
    )
    .unwrap();
    assert_eq!(missing["http"]["totals"]["endpoints"], 0, "{missing}");
    assert_eq!(
        missing["http"]["filters"]["changed_files_not_in_graph"],
        json!(["does/not/exist.js"]),
        "{missing}"
    );
}
