//! architecture-1: a component path that selects no file must not verify as
//! PASS, and spellings of the same prefix must select the same files.

use crate::contract_fixture::{contract, forbid, layered, verify, verify_error, write};
use blazingly_json::json;

#[test]
fn harmless_path_spellings_select_the_same_files() {
    let fixture = layered();
    write(&fixture, &contract("src/domain", &json!([forbid()])));
    let reference = verify(&fixture);
    assert_eq!(reference["state"], "BLOCKED", "{reference}");
    for spelling in [
        "src/domain/",
        "./src/domain",
        "src\\domain",
        "./src//domain/",
    ] {
        write(&fixture, &contract(spelling, &json!([forbid()])));
        let report = verify(&fixture);
        assert_eq!(report["state"], "BLOCKED", "{spelling}: {report}");
        assert_eq!(report["new"], reference["new"], "{spelling}: {report}");
        assert_eq!(report["enforceable"], true, "{spelling}: {report}");
    }
}

#[test]
fn a_rule_component_that_selects_nothing_blocks_with_a_diagnostic() {
    let fixture = layered();
    for (spelling, suggestion) in [
        ("SRC/domain", Some("src/domain")),
        ("src/nonexistent", None),
    ] {
        write(&fixture, &contract(spelling, &json!([forbid()])));
        let report = verify(&fixture);
        assert_eq!(report["state"], "BLOCKED", "{spelling}: {report}");
        assert_eq!(report["enforceable"], false, "{spelling}: {report}");
        let diagnostic = &report["contract_diagnostics"][0];
        assert_eq!(diagnostic["code"], "component_matches_no_file", "{report}");
        assert_eq!(diagnostic["component"], "domain", "{report}");
        assert_eq!(diagnostic["severity"], "error", "{report}");
        assert_eq!(diagnostic["rules"], json!(["domain-no-infra"]), "{report}");
        match suggestion {
            Some(path) => assert_eq!(diagnostic["did_you_mean"], json!([path]), "{report}"),
            None => assert!(diagnostic.get("did_you_mean").is_none(), "{report}"),
        }
    }
}

#[test]
fn an_unreferenced_empty_component_is_a_warning_that_does_not_block() {
    let fixture = layered();
    let mut declared = contract("src/domain", &json!([]));
    declared["components"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": "later", "paths": ["src/later"]}));
    write(&fixture, &declared);
    let report = verify(&fixture);
    assert_eq!(report["state"], "PASS", "{report}");
    assert_eq!(report["enforceable"], true, "{report}");
    assert_eq!(
        report["contract_diagnostics"][0]["severity"], "warn",
        "{report}"
    );
    assert_eq!(report["contract_diagnostics"][0]["component"], "later");
}

#[test]
fn paths_that_cannot_be_literal_prefixes_are_rejected() {
    let fixture = layered();
    for (spelling, expected) in [
        ("src/domain/**", "glob"),
        ("/src/domain", "absolute"),
        ("../src/domain", ".."),
        (".", "root"),
    ] {
        write(&fixture, &contract(spelling, &json!([forbid()])));
        let error = verify_error(&fixture);
        assert!(error.contains(expected), "{spelling}: {error}");
        assert!(error.contains("domain"), "{spelling}: {error}");
    }
}
