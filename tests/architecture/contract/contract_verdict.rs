//! architecture-9, -12, -13, -18, -19: bounded verdicts, explanations that
//! carry their evidence, and contract tools that refuse what they cannot use.

use crate::contract_fixture::{call, contract, forbid, layered, verify, write};
use crate::support::GitFixture;
use blazingly_json::json;

#[test]
fn verdict_lists_are_bounded_and_totalled() {
    let fixture = GitFixture::new();
    for index in 0..7 {
        fixture.write(
            &format!("src/domain/user{index}.js"),
            "import { db } from '../infra/db.js';\nexport const user = db;\n",
        );
    }
    fixture.write("src/infra/db.js", "export const db = 1;\n");
    write(&fixture, &contract("src/domain", &json!([forbid()])));
    let bounded = call(&fixture, "verify_architecture", json!({"max_results": 2})).unwrap();
    assert_eq!(bounded["state"], "BLOCKED", "{bounded}");
    assert_eq!(bounded["new"].as_array().unwrap().len(), 2, "{bounded}");
    assert_eq!(bounded["new_total"], 7, "{bounded}");
    assert_eq!(bounded["truncated"], true, "{bounded}");
    let every = call(&fixture, "verify_architecture", json!({"max_results": 0})).unwrap();
    assert_eq!(every["new"].as_array().unwrap().len(), 7, "{every}");
    assert_eq!(every["truncated"], false, "{every}");
    let unknown = call(&fixture, "verify_architecture", json!({"bogus_arg": 1})).unwrap_err();
    assert!(unknown.contains("bogus_arg"), "{unknown}");
}

#[test]
fn explanations_carry_the_evidence_that_decides_them() {
    let fixture = layered();
    fixture.write("src/infra/big.js", &"export const line = 1;\n".repeat(12));
    let mut declared = contract("src/domain", &json!([forbid()]));
    declared["budgets"] = json!({"maxFileLoc": 10});
    write(&fixture, &declared);
    let report = verify(&fixture);
    let fingerprint = |rule: &str| {
        report["new"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["rule"]["id"] == rule)
            .map_or_else(
                || panic!("{rule}: {report}"),
                |row| row["fingerprint"].clone(),
            )
    };
    let explain = |fingerprint| {
        call(
            &fixture,
            "explain_architecture_violation",
            json!({"fingerprint": fingerprint}),
        )
        .unwrap()
    };
    let budget = explain(fingerprint("budget.maxFileLoc"));
    assert_eq!(budget["bucket"], "new", "{budget}");
    assert_eq!(budget["blocking"], true, "{budget}");
    let evidence = &budget["violation"]["evidence"];
    assert_eq!(evidence["file"], "src/infra/big.js", "{budget}");
    assert_eq!(evidence["actual"], 12, "{budget}");
    assert_eq!(evidence["maximum"], 10, "{budget}");
    assert_eq!(budget["violation"]["severity"], "error", "{budget}");

    let dependency = explain(fingerprint("domain-no-infra"));
    let violation = &dependency["violation"];
    assert_eq!(violation["category"], "dependency", "{dependency}");
    assert_eq!(violation["action"], "forbid", "{dependency}");
    assert_eq!(violation["edge"]["kind"], "imports", "{dependency}");
    assert_eq!(violation["edge"]["line"], 1, "{dependency}");
    assert_eq!(
        violation["evidence"]["target_component"], "infra",
        "{dependency}"
    );
}

#[test]
fn explanation_refuses_a_contract_the_verification_refuses() {
    let fixture = layered();
    let mut rule = forbid();
    rule["action"] = json!("deny");
    write(&fixture, &contract("src/domain", &json!([rule])));
    for (tool, args) in [
        (
            "explain_architecture_violation",
            json!({"fingerprint": "none"}),
        ),
        (
            "propose_architecture_exception",
            json!({"fingerprint": "none", "reason": "x"}),
        ),
    ] {
        let error = call(&fixture, tool, args).unwrap_err();
        assert!(error.contains("deny"), "{tool}: {error}");
    }
}

#[test]
fn the_contract_tool_validates_its_arguments_and_previews_a_candidate() {
    let fixture = layered();
    write(&fixture, &contract("SRC/domain", &json!([forbid()])));
    let configured = call(&fixture, "get_architecture_contract", json!({})).unwrap();
    assert_eq!(configured["state"], "CONFIGURED", "{configured}");
    let diagnostic = &configured["contract_diagnostics"][0];
    assert_eq!(
        diagnostic["code"], "component_matches_no_file",
        "{configured}"
    );
    for args in [
        json!({"action": "bogus"}),
        json!({"candidate_contract": "notobject"}),
        json!({"baseline_mode": 5}),
        json!({"zzz": true}),
    ] {
        assert!(
            call(&fixture, "get_architecture_contract", args.clone()).is_err(),
            "{args}"
        );
    }
    let candidate = contract("./src/domain/", &json!([forbid()]));
    let preview = call(
        &fixture,
        "get_architecture_contract",
        json!({"action": "preview", "candidate_contract": candidate}),
    )
    .unwrap();
    assert_eq!(preview["state"], "PREVIEW", "{preview}");
    assert_eq!(preview["verification"]["enforceable"], true, "{preview}");
    assert_eq!(
        preview["contract"]["components"][0]["paths"],
        json!(["src/domain"])
    );
    assert_eq!(preview["write"], "NONE");
    let mut broken = contract("src/domain", &json!([forbid()]));
    broken["dependencyRules"][0]["kinds"] = json!([]);
    let rejected = call(
        &fixture,
        "get_architecture_contract",
        json!({"action": "preview", "candidate_contract": broken}),
    )
    .unwrap_err();
    assert!(rejected.starts_with("candidate_contract:"), "{rejected}");
}

#[test]
fn capability_flags_are_typed_and_a_capability_fingerprint_is_named() {
    let fixture = layered();
    let flag = call(
        &fixture,
        "verify_capabilities",
        json!({"include_tests": "yes"}),
    )
    .unwrap_err();
    assert!(flag.contains("include_tests must be a boolean"), "{flag}");
    fixture.write(
        "src/infra/routes.js",
        "export function list(){ return 1; }\nrouter.get('/api/items', list);\n",
    );
    let unconfigured = call(&fixture, "verify_capabilities", json!({})).unwrap();
    assert_eq!(unconfigured["state"], "NOT_CONFIGURED", "{unconfigured}");
    assert_eq!(
        unconfigured["unmapped"].as_array().unwrap().len() as u64,
        unconfigured["unmapped_total"].as_u64().unwrap(),
        "{unconfigured}"
    );
    let mut declared = contract("src/domain", &json!([]));
    declared["capabilities"] = json!([{"id": "gone", "endpoints": ["GET /api/gone"]}]);
    write(&fixture, &declared);
    let capabilities = call(&fixture, "verify_capabilities", json!({})).unwrap();
    let fingerprint = capabilities["orphaned"][0]["fingerprint"].clone();
    let explained = call(
        &fixture,
        "explain_architecture_violation",
        json!({"fingerprint": fingerprint}),
    )
    .unwrap();
    assert_eq!(explained["state"], "NOT_FOUND", "{explained}");
    assert_eq!(
        explained["capability_finding"]["capability"], "gone",
        "{explained}"
    );
}
