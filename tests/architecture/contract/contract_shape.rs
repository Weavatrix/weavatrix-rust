//! architecture-2, -8, -20: malformed rules, unread sections and silent
//! defaults must not verify as PASS.

use crate::contract_fixture::{contract, forbid, layered, verify, verify_error, write};
use blazingly_json::{Value, json};

fn with_rule(change: impl FnOnce(&mut Value)) -> Value {
    let mut rule = forbid();
    change(&mut rule);
    contract("src/domain", &json!([rule]))
}

#[test]
fn malformed_component_rules_are_rejected() {
    let fixture = layered();
    let cases = [
        (
            with_rule(|rule| drop(rule.as_object_mut().unwrap().remove("kinds"))),
            "kinds",
        ),
        (with_rule(|rule| rule["kinds"] = json!([])), "kinds"),
        (with_rule(|rule| rule["from"] = json!("domain")), "from"),
        (with_rule(|rule| rule["to"] = json!("infra")), "to"),
        (
            with_rule(|rule| rule["to"] = json!(["infrastructure"])),
            "infrastructure",
        ),
        (with_rule(|rule| rule["from"] = json!(["domian"])), "domian"),
        (
            with_rule(|rule| drop(rule.as_object_mut().unwrap().remove("id"))),
            "id",
        ),
        (
            contract("src/domain", &json!([forbid(), forbid()])),
            "more than once",
        ),
    ];
    for (declared, expected) in cases {
        write(&fixture, &declared);
        let error = verify_error(&fixture);
        assert!(error.contains(expected), "{declared}: {error}");
        assert!(error.contains("rejected rather than skipped"), "{error}");
    }
}

#[test]
fn malformed_sections_are_rejected() {
    let fixture = layered();
    let mut object_rules = contract("src/domain", &json!([]));
    object_rules["dependencyRules"] = json!({"domain-no-infra": forbid()});
    let mut string_paths = contract("src/domain", &json!([forbid()]));
    string_paths["components"][0]["paths"] = json!("src/domain");
    let mut duplicate = contract("src/domain", &json!([forbid()]));
    duplicate["components"][1]["id"] = json!("domain");
    let mut budget = contract("src/domain", &json!([]));
    budget["budgets"] = json!({"maxFanOut": 1});
    let mut enforcement = contract("src/domain", &json!([]));
    enforcement["enforcement"] = json!("bogus-mode");
    let mut baseline = contract("src/domain", &json!([]));
    baseline["ratchet"]["baseline"]["fingerprints"] = json!("bc4ad12f37392ac5");
    let mut exceptions = contract("src/domain", &json!([]));
    exceptions["exceptions"] = json!("none");
    for (declared, expected) in [
        (baseline, "ratchet.baseline.fingerprints"),
        (exceptions, "exceptions must be an array"),
        (object_rules, "dependencyRules must be an array"),
        (string_paths, "paths must be a non-empty array"),
        (duplicate, "more than once"),
        (budget, "maxFanOut"),
        (enforcement, "enforcement"),
    ] {
        write(&fixture, &declared);
        let error = verify_error(&fixture);
        assert!(error.contains(expected), "{declared}: {error}");
    }
}

#[test]
fn a_section_the_engine_does_not_read_blocks_the_verdict() {
    let fixture = layered();
    let mut declared = contract("src/domain", &json!([]));
    declared["technologies"] = json!({"required": ["rust"], "forbidden": ["javascript"]});
    write(&fixture, &declared);
    let report = verify(&fixture);
    assert_eq!(report["state"], "BLOCKED", "{report}");
    assert_eq!(report["enforceable"], false, "{report}");
    assert_eq!(report["new"], json!([]), "{report}");
    let diagnostic = &report["contract_diagnostics"][0];
    assert_eq!(diagnostic["code"], "unevaluated_section", "{report}");
    assert_eq!(diagnostic["section"], "technologies", "{report}");
}

#[test]
fn every_row_names_its_severity_and_strict_contracts_grandfather_nothing() {
    let fixture = layered();
    write(&fixture, &contract("src/domain", &json!([forbid()])));
    let report = verify(&fixture);
    let row = &report["new"][0];
    assert_eq!(row["rule"]["severity"], "error", "{report}");
    assert_eq!(row["category"], "dependency", "{report}");
    assert_eq!(row["edge"]["kind"], "imports", "{report}");
    let fingerprint = row["fingerprint"].clone();

    let mut baselined = contract("src/domain", &json!([forbid()]));
    baselined["ratchet"]["baseline"]["fingerprints"] = json!([fingerprint]);
    write(&fixture, &baselined);
    let ratchet = verify(&fixture);
    assert_eq!(ratchet["state"], "PASS", "{ratchet}");
    assert_eq!(ratchet["existing_total"], 1, "{ratchet}");

    baselined["enforcement"] = json!("strict");
    write(&fixture, &baselined);
    let strict = verify(&fixture);
    assert_eq!(strict["state"], "BLOCKED", "{strict}");
    assert_eq!(strict["enforcement"], "strict", "{strict}");
    assert_eq!(strict["new"][0]["fingerprint"], fingerprint, "{strict}");
}
