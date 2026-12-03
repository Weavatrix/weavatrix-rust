#![cfg(feature = "git")]

use crate::language_fixture::Fixture;
use blazingly_json::json;
use weavatrix_rust::{Weavatrix, tools};

#[test]
fn changed_files_select_dependent_and_name_convention_suites() {
    let fixture = Fixture::new();
    fixture.write("services/init.js", "export function init(){ return 1; }\n");
    fixture.write(
        "services/consumer.js",
        "import { init } from './init.js';\nexport const start = () => init();\n",
    );
    fixture.write(
        "tests/init.test.js",
        "import { init } from '../services/init.js';\ntest('init', () => init());\n",
    );
    fixture.write(
        "tests/integration/consumer.spec.js",
        "import { start } from '../../services/consumer.js';\ntest('start', () => start());\n",
    );
    fixture.write("tests/unrelated.test.js", "test('unrelated', () => 1);\n");
    let mut engine = Weavatrix::open(&fixture.root).unwrap();

    let report = tools::call(
        &mut engine,
        "select_tests",
        json!({"files": ["services/init.js"], "depth": 3}),
    )
    .unwrap();
    let paths = report["tests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|test| test["path"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();

    assert!(
        paths.contains(&"tests/init.test.js".to_owned()),
        "direct suite by dependency and name: {report:?}"
    );
    assert!(
        paths.contains(&"tests/integration/consumer.spec.js".to_owned()),
        "transitive dependent suite through consumer.js: {report:?}"
    );
    assert!(
        !paths.contains(&"tests/unrelated.test.js".to_owned()),
        "an unrelated suite is not selected: {report:?}"
    );
    assert_eq!(report["coverage_evidence"]["present"], false);
}

#[test]
fn the_default_depth_reaches_a_suite_five_imports_away() {
    let fixture = Fixture::new();
    fixture.write("lib/alpha.js", "export const alpha = 1;\n");
    for (name, previous) in [
        ("bravo", "alpha"),
        ("charlie", "bravo"),
        ("delta", "charlie"),
        ("echo", "delta"),
    ] {
        fixture.write(
            &format!("lib/{name}.js"),
            &format!(
                "import {{ {previous} }} from './{previous}.js';\nexport const {name} = {previous};\n"
            ),
        );
    }
    fixture.write(
        "tests/journey.test.js",
        "import { echo } from '../lib/echo.js';\ntest('journey', () => echo);\n",
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let mut selected = |args| {
        let report = tools::call(&mut engine, "select_tests", args).unwrap();
        report["tests"]
            .as_array()
            .unwrap()
            .iter()
            .any(|test| test["path"] == "tests/journey.test.js")
    };

    assert!(
        selected(json!({"files": ["lib/alpha.js"]})),
        "default depth 6 follows alpha <- bravo <- charlie <- delta <- echo <- journey"
    );
    assert!(
        !selected(json!({"files": ["lib/alpha.js"], "depth": 3})),
        "an explicit depth 3 stops before the suite"
    );
}

#[test]
fn changed_test_files_select_themselves_and_ranking_prefers_proximity() {
    let fixture = Fixture::new();
    fixture.write("src/lib.js", "export const value = 1;\n");
    fixture.write(
        "tests/lib.test.js",
        "import { value } from '../src/lib.js';\ntest('value', () => value);\n",
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();

    let self_selected = tools::call(
        &mut engine,
        "select_tests",
        json!({"files": ["tests/lib.test.js"]}),
    )
    .unwrap();
    let tests = self_selected["tests"].as_array().unwrap();
    assert_eq!(tests.len(), 1);
    assert_eq!(tests[0]["path"], "tests/lib.test.js");
    assert_eq!(tests[0]["distance"], 0);
    assert_eq!(tests[0]["reasons"][0]["kind"], "changed_test");

    let ranked = tools::call(
        &mut engine,
        "select_tests",
        json!({"files": ["src/lib.js"]}),
    )
    .unwrap();
    let first = &ranked["tests"][0];
    assert_eq!(first["path"], "tests/lib.test.js");
    assert!(
        first["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|reason| reason["kind"] == "dependent"),
        "the suite is selected through the reverse dependency: {ranked:?}"
    );

    assert!(
        tools::call(
            &mut engine,
            "select_tests",
            json!({"files": ["src/lib.js"], "precision": "lsp"}),
        )
        .unwrap_err()
        .contains("precision"),
        "unsupported precision is an explicit error"
    );
}

#[test]
fn python_and_go_conventions_select_by_name() {
    let fixture = Fixture::new();
    fixture.write("app/report.py", "def build():\n    return 1\n");
    fixture.write(
        "tests/test_report.py",
        "from app.report import build\n\ndef test_build():\n    assert build() == 1\n",
    );
    fixture.write(
        "pkg/parser.go",
        "package pkg\n\nfunc Parse() int { return 1 }\n",
    );
    fixture.write(
        "pkg/parser_test.go",
        "package pkg\n\nimport \"testing\"\n\nfunc TestParse(t *testing.T) { Parse() }\n",
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();

    let report = tools::call(
        &mut engine,
        "select_tests",
        json!({"files": ["app/report.py", "pkg/parser.go"]}),
    )
    .unwrap();
    let paths = report["tests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|test| test["path"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    assert!(
        paths.contains(&"tests/test_report.py".to_owned()),
        "{report:?}"
    );
    assert!(
        paths.contains(&"pkg/parser_test.go".to_owned()),
        "{report:?}"
    );
}

#[test]
fn changed_bun_suites_win_and_weak_name_mentions_stay_out_when_evidence_exists() {
    let fixture = Fixture::new();
    fixture.write("src/query/change.js", "export const change = () => 1;\n");
    for suffix in ["e2e", "itest"] {
        fixture.write(
            &format!("src/query/__test__/change.{suffix}.js"),
            "import { change } from '../change.js';\ntest('change', change);\n",
        );
    }
    fixture.write("tests/weak.test.js", "test('query', () => 1);\n");
    fixture.write("tests/test_change.py", "def test_other(): pass\n");
    fixture.write("tests/swift/ParserTests.swift", "func testParse() {}\n");
    fixture.write("tests/cpp/parser_test.cpp", "void test_parse() {}\n");
    fixture.write("src/Parser.swift", "func parse() {}\n");
    fixture.write("src/parser.cpp", "void parse() {}\n");
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let call = |engine: &mut Weavatrix, args| tools::call(engine, "select_tests", args).unwrap();
    let report = call(
        &mut engine,
        json!({
            "files": ["src/query/change.js", "src/query/__test__/change.e2e.js"], "max_tests": 1
        }),
    );
    assert_eq!(
        report["tests"][0]["path"], "src/query/__test__/change.e2e.js",
        "{report}"
    );
    assert_eq!(
        report["tests"][0]["reasons"][0]["kind"], "changed_test",
        "{report}"
    );
    assert!(
        report["limits"]
            .as_array()
            .unwrap()
            .iter()
            .any(|limit| limit == "max_tests"),
        "{report}"
    );
    let report = call(
        &mut engine,
        json!({"files": ["src/query/change.js", "src/Parser.swift", "src/parser.cpp"]}),
    );
    let listed = report["tests"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row["path"].as_str())
        .collect::<Vec<_>>();
    assert_eq!(listed.len(), 4, "{report}");
    assert!(
        listed.contains(&"src/query/__test__/change.itest.js"),
        "{report}"
    );
    assert!(
        listed.contains(&"tests/swift/ParserTests.swift"),
        "{report}"
    );
    assert!(listed.contains(&"tests/cpp/parser_test.cpp"), "{report}");
}

#[test]
fn a_test_that_names_the_parent_module_is_selected_without_an_import_edge() {
    let fixture = Fixture::new();
    fixture.write(
        "src/operations/history/walk.rs",
        "pub fn commits() -> u8 { 1 }\n",
    );
    fixture.write(
        "tests/repo/git_fetch.rs",
        "fn boundary() { let _ = \"git_history\"; }\n",
    );
    fixture.write("tests/other.rs", "fn unrelated() { let _ = 1; }\n");
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(
        &mut engine,
        "select_tests",
        json!({"files": ["src/operations/history/walk.rs"]}),
    )
    .unwrap();
    let tests = report["tests"].as_array().unwrap();
    assert!(
        tests.iter().any(|test| {
            test["path"] == "tests/repo/git_fetch.rs"
                && test["reasons"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|reason| reason["kind"] == "module_mention")
        }),
        "{report}"
    );
    assert!(
        tests.iter().all(|test| test["path"] != "tests/other.rs"),
        "{report}"
    );
}
