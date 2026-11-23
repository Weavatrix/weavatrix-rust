use crate::support::GitFixture;
use blazingly_json::{Value, json};
use weavatrix_rust::{Weavatrix, tools};

/// The repo-lens regression: `.prettierrc.json`, `README.md` and `ROADMAP.md`
/// each became a standalone architecture component in the derived starter.
#[test]
fn the_starter_contract_derives_components_from_production_modules_only() {
    let fixture = GitFixture::new();
    fixture.write("README.md", "# app\n");
    fixture.write("ROADMAP.md", "later\n");
    fixture.write(".prettierrc.json", "{}\n");
    fixture.write("tsconfig.json", "{}\n");
    fixture.write("index.js", "export const boot = 1;\n");
    fixture.write("src/app.js", "export const app = 1;\n");

    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(&mut engine, "get_architecture_contract", json!({})).unwrap();
    assert_eq!(report["state"], "NOT_CONFIGURED");
    let ids = report["starter"]["components"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|component| component["id"].as_str().map(str::to_owned))
        .collect::<Vec<_>>();
    assert_eq!(
        ids,
        vec!["src".to_owned(), "root".to_owned()],
        "documentation and tool configuration are not components: {report}"
    );
}

#[test]
fn oversized_file_and_function_budgets_block_with_stable_evidence() {
    let fixture = GitFixture::new();
    fixture.write(
        "src/large.rs",
        "pub fn large() {\n\
         let one = 1;\n\
         let two = 2;\n\
         let three = 3;\n\
         let four = 4;\n\
         let _sum = one + two + three + four;\n\
         }\n",
    );
    fixture.write(".weavatrix/architecture.json", &contract(5, 3, 0));

    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let first = tools::call(&mut engine, "verify_architecture", json!({})).unwrap();
    let second = tools::call(&mut engine, "verify_architecture", json!({})).unwrap();

    assert_eq!(first["state"], "BLOCKED");
    assert_eq!(first["enforceable"], true);
    assert_eq!(fingerprints(&first), fingerprints(&second));
    let file = violation(&first, "budget.maxFileLoc");
    assert_eq!(file["evidence"]["file"], "src/large.rs");
    assert_eq!(file["evidence"]["actual"], 7);
    assert_eq!(file["evidence"]["maximum"], 5);
    let function = violation(&first, "budget.maxFunctionLoc");
    assert_eq!(function["evidence"]["file"], "src/large.rs");
    assert_eq!(function["evidence"]["symbol"], "large");
    assert_eq!(function["evidence"]["actual"], 7);
    assert_eq!(function["evidence"]["maximum"], 3);
}

#[test]
fn runtime_cycle_budget_blocks_with_cycle_evidence() {
    let fixture = GitFixture::new();
    fixture.write(
        "src/a.ts",
        "import { b } from './b';\nexport function a() { return b(); }\n",
    );
    fixture.write(
        "src/b.ts",
        "import { a } from './a';\nexport function b() { return a(); }\n",
    );
    fixture.write(".weavatrix/architecture.json", &contract(20, 10, 0));

    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(&mut engine, "verify_architecture", json!({})).unwrap();

    assert_eq!(report["state"], "BLOCKED");
    let cycle = violation(&report, "budget.runtimeCycles");
    assert_eq!(cycle["evidence"]["actual"], 1);
    assert_eq!(cycle["evidence"]["maximum"], 0);
    assert_eq!(
        cycle["evidence"]["cycle"],
        json!(["file:src/a.ts", "file:src/b.ts"])
    );
}

/// One cycle and two cycles used to share the fingerprint 56a8c9f36dce35a5,
/// so an exception written for one cycle accepted every later one.
#[test]
fn each_runtime_cycle_has_its_own_fingerprint_and_exception() {
    let fixture = GitFixture::new();
    let pair = |left: &str, right: &str| {
        fixture.write(
            &format!("src/{left}.ts"),
            &format!("import {{ {right} }} from './{right}';\nexport function {left}() {{ return {right}(); }}\n"),
        );
        fixture.write(
            &format!("src/{right}.ts"),
            &format!("import {{ {left} }} from './{left}';\nexport function {right}() {{ return {left}(); }}\n"),
        );
    };
    pair("a", "b");
    fixture.write(".weavatrix/architecture.json", &contract(20, 10, 0));
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let one = tools::call(&mut engine, "verify_architecture", json!({})).unwrap();
    let first = cycle_fingerprints(&one);
    assert_eq!(first.len(), 1, "{one}");

    pair("x", "y");
    let mut accepted: Value = blazingly_json::from_str(&contract(20, 10, 0)).unwrap();
    accepted["exceptions"] = json!([{"fingerprint": first[0], "reason": "one cycle accepted"}]);
    fixture.write(
        ".weavatrix/architecture.json",
        &blazingly_json::to_string(&accepted).unwrap(),
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let two = tools::call(&mut engine, "verify_architecture", json!({})).unwrap();
    assert_eq!(
        two["state"], "BLOCKED",
        "the second cycle is not excepted: {two}"
    );
    let fresh = cycle_fingerprints(&two);
    assert_eq!(fresh.len(), 1, "{two}");
    assert_ne!(fresh[0], first[0], "{two}");
    assert_eq!(
        two["new"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["fingerprint"] == fresh[0].as_str())
            .unwrap()["evidence"]["cycle"],
        json!(["file:src/x.ts", "file:src/y.ts"])
    );
    assert_eq!(two["excepted"][0]["fingerprint"], json!(first[0]), "{two}");
    assert_eq!(two["exceptions_stale"], json!([]), "{two}");

    // A budget of one leaves room for the cycle the exception does not cover.
    accepted["budgets"]["runtimeCycles"] = json!(1);
    fixture.write(
        ".weavatrix/architecture.json",
        &blazingly_json::to_string(&accepted).unwrap(),
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let room = tools::call(&mut engine, "verify_architecture", json!({})).unwrap();
    assert_eq!(room["state"], "PASS", "{room}");
    assert_eq!(room["excepted_total"], 1, "{room}");
}

fn cycle_fingerprints(report: &Value) -> Vec<String> {
    report["new"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["rule"]["id"] == "budget.runtimeCycles")
        .map(|row| row["fingerprint"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn compliant_fixture_passes_every_budget() {
    let fixture = GitFixture::new();
    fixture.write("src/lib.rs", "pub fn answer() -> u32 {\n    42\n}\n");
    fixture.write(".weavatrix/architecture.json", &contract(10, 5, 0));

    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(&mut engine, "verify_architecture", json!({})).unwrap();

    assert_eq!(report["state"], "PASS");
    assert_eq!(report["enforceable"], true);
    assert_eq!(report["new"], json!([]));
}

#[test]
fn missing_contract_remains_explicitly_not_configured() {
    let fixture = GitFixture::new();
    fixture.write("src/lib.rs", "pub fn answer() -> u32 { 42 }\n");

    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(&mut engine, "verify_architecture", json!({})).unwrap();

    assert_eq!(report["state"], "NOT_CONFIGURED");
    assert_eq!(report["enforceable"], false);
    assert_eq!(report["starter"]["budgets"]["maxFileLoc"], 300);
    assert_eq!(report["starter"]["budgets"]["maxFunctionLoc"], 100);
    assert_eq!(report["starter"]["budgets"]["runtimeCycles"], 0);
}

#[test]
fn malformed_budget_is_rejected_instead_of_silently_skipped() {
    let fixture = GitFixture::new();
    fixture.write("src/lib.rs", "pub fn answer() -> u32 { 42 }\n");
    fixture.write(
        ".weavatrix/architecture.json",
        r#"{
          "components": [{"id": "src", "paths": ["src"]}],
          "dependencyRules": [],
          "budgets": {"maxFileLoc": "three hundred"}
        }"#,
    );

    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let error = tools::call(&mut engine, "verify_architecture", json!({}))
        .expect_err("invalid budgets must fail closed");

    assert!(error.contains("maxFileLoc"));
    assert!(error.contains("non-negative integer"));
}

fn contract(max_file: u64, max_function: u64, runtime_cycles: u64) -> String {
    format!(
        r#"{{
          "components": [{{"id": "src", "paths": ["src"]}}],
          "dependencyRules": [],
          "budgets": {{
            "maxFileLoc": {max_file},
            "maxFunctionLoc": {max_function},
            "runtimeCycles": {runtime_cycles}
          }},
          "ratchet": {{"baseline": {{"fingerprints": []}}}}
        }}"#
    )
}

fn violation<'report>(report: &'report Value, rule: &str) -> &'report Value {
    report["new"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["rule"]["id"] == rule)
        .unwrap_or_else(|| panic!("missing violation for {rule}: {report}"))
}

fn fingerprints(report: &Value) -> Vec<&str> {
    report["new"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["fingerprint"].as_str())
        .collect()
}
