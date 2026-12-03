use crate::{language_fixture::Fixture, support::GitFixture};
use blazingly_json::{Value, json};
use weavatrix_rust::{Weavatrix, tools};

fn suites(report: &Value) -> Vec<&str> {
    report["tests"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row["path"].as_str())
        .collect()
}

#[test]
fn rust_plan_proves_the_argument_from_the_requested_revision() {
    let fixture = GitFixture::new();
    fixture.write(
        "Cargo.toml",
        "[package]\nname = \"router_demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    fixture.write(
        "src/lib.rs",
        "mod subject;\n\
          pub fn call(data: u8, key: &str) -> u8 { dispatch(key, data) }\n\
          fn dispatch(key: &str, data: u8) -> u8 {\n\
              match key {\n\
                  \"capture\" | \"capture_alias\" => subject::capture(data),\n\
                  \"list\" => data,\n\
                  _ => 0,\n\
              }\n\
          }\n",
    );
    fixture.write(
        "src/subject.rs",
        "pub fn capture(input: u8) -> u8 { input }\n",
    );
    let right =
        "#[test]\nfn calls_capture() { assert_eq!(router_demo::call(4, \"capture_alias\"), 5); }\n";
    let wrong = "#[test]\nfn calls_list() { assert_eq!(router_demo::call(4, \"list\"), 4); assert_eq!(\"capture\", \"capture\"); }\n";
    fixture.write("tests/capture.rs", right);
    fixture.write("tests/list.rs", wrong);
    fixture.write(
        "tests/dynamic.rs",
        "#[test]\nfn unknown() { let key = String::new(); router_demo::call(4, &key); }\n",
    );
    fixture.commit("base");
    fixture.write(
        "src/subject.rs",
        "pub fn capture(input: u8) -> u8 { input + 1 }\n",
    );
    fixture.commit("candidate");
    fixture.write("tests/capture.rs", wrong);
    fixture.write("tests/list.rs", right);
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let args = json!({"base_ref": "HEAD~1", "head_ref": "HEAD", "detail": "plan"});
    let report = tools::call(&mut engine, "select_tests", args).unwrap();
    assert_eq!(suites(&report), ["tests/capture.rs"], "{report}");
    let matched = &report["tests"][0];
    assert_eq!(
        matched["via"],
        json!(["calls_capture", "call", "dispatch", "capture"]),
        "{report}"
    );
    assert_eq!(matched["dispatch"][0]["key"], "capture_alias", "{report}");
    assert_eq!(
        matched["dispatch"][0]["file"], "tests/capture.rs",
        "{report}"
    );
    assert_eq!(matched["dispatch"][0]["line"], 2, "{report}");
    assert_eq!(matched["dispatch"][0]["argument"], 2, "{report}");
    assert!(
        report["limits"]
            .as_array()
            .unwrap()
            .contains(&json!("dispatch_key_unresolved")),
        "{report}"
    );

    let verified = tools::call(
        &mut engine,
        "verified_change",
        json!({
            "base_ref": "HEAD~1", "head_ref": "HEAD", "task": "Verify capture"
        }),
    )
    .unwrap();
    assert_eq!(
        verified["tests"]["selection"]["tests"], report["tests"],
        "{verified}"
    );
}

#[test]
fn javascript_plan_checks_each_call_site_and_skips_decoy_literals() {
    let fixture = Fixture::new();
    fixture.write(
        "src/subject.js",
        "export function capture() { return 1; }\n",
    );
    fixture.write(
        "src/router.js",
        "import { capture } from './subject.js';\n\
        export function call(left, key) { return dispatch(key, left); }\n\
        function dispatch(key, left) {\n  switch (key) {\n\
          case 'capture':\n  case 'capture_alias': return capture();\n\
          case 'list': return left;\n  default: return 0;\n  }\n}\n",
    );
    fixture.write(
        "tests/capture.test.js",
        "import { call } from '../src/router.js';\n\
        test('actual capture', () => { call(1, 'list'); return call(1, 'capture_alias'); });\n",
    );
    fixture.write(
        "tests/list.test.js",
        "import { call } from '../src/router.js';\n\
        test('capture', () => call('capture', 'list'));\n",
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(
        &mut engine,
        "select_tests",
        json!({"files": ["src/subject.js"], "detail": "plan"}),
    )
    .unwrap();
    assert_eq!(suites(&report), ["tests/capture.test.js"], "{report}");
    assert_eq!(
        report["tests"][0]["dispatch"][0]["key"], "capture_alias",
        "{report}"
    );
}

#[test]
fn rust_plan_checks_the_route_key_and_the_requested_mode() {
    let fixture = Fixture::new();
    fixture.write(
        "Cargo.toml",
        "[package]\nname = \"mode_demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    fixture.write("src/subject.rs", "pub fn run() -> u8 { 1 }\n");
    fixture.write("src/lib.rs", "mod subject;\nuse serde_json::Value;\n\
        pub fn call(key: &str, options: Value) -> u8 { dispatch(key, &options) }\n\
        fn dispatch(key: &str, options: &Value) -> u8 {\n\
          match key {\n            \"select\" => select(options),\n            _ => 0,\n          }\n        }\n\
        fn select(options: &Value) -> u8 {\n\
          match options[\"detail\"].as_str().unwrap_or(\"candidates\") {\n\
            \"plan\" => subject::run(),\n            _ => 0,\n          }\n        }\n");
    for (name, key, body) in [
        ("exact", "select", r#"{"detail":"plan"}"#),
        ("default", "select", r#"{"description":"plan"}"#),
        ("wrong_tool", "audit", r#"{"detail":"plan"}"#),
        ("wrong_mode", "select", r#"{"detail":"candidates"}"#),
    ] {
        fixture.write(&format!("tests/{name}.rs"), &format!(
            "use serde_json::json;\n#[test]\nfn run() {{ mode_demo::call(\"{key}\", json!({body})); }}\n"
        ));
    }
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let plan = tools::call(
        &mut engine,
        "select_tests",
        json!({"files": ["src/subject.rs"], "detail": "plan"}),
    )
    .unwrap();
    assert_eq!(suites(&plan), ["tests/exact.rs"], "{plan}");
    let proofs = plan["tests"][0]["dispatch"].as_array().unwrap();
    assert!(
        proofs.iter().any(|proof| proof["key"] == "select"),
        "{plan}"
    );
    assert!(
        proofs
            .iter()
            .any(|proof| proof["field"] == "detail" && proof["key"] == "plan"),
        "{plan}"
    );
}
