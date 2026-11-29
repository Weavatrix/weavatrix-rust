#![cfg(feature = "git")]

//! A change under a dispatch hub: suites that name a key whose handler reaches
//! the change rank first, suites that reach it only through the hub form a
//! weak tail, and a source file's own tests select it.

use crate::language_fixture::Fixture;
use blazingly_json::{Value, json};
use std::fmt::Write as _;
use weavatrix_rust::{Weavatrix, tools};

const TOOLS: [&str; 6] = ["alpha", "beta", "gamma", "delta", "epsilon", "zeta"];

fn rust_dispatch_crate() -> Fixture {
    let fixture = Fixture::new();
    fixture.write(
        "Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    fixture.write("src/lib.rs", "pub mod ops;\npub use ops as tools;\n");
    let mut ops = String::new();
    for tool in TOOLS {
        let _ = writeln!(ops, "mod {tool};");
    }
    ops.push_str("\npub fn call(name: &str) -> u8 {\n    dispatch(name)\n}\n\n");
    // A direct path through the hub's file that is not the dispatch.
    ops.push_str("pub fn alpha_version() -> u8 {\n    alpha::run()\n}\n\n");
    ops.push_str("fn dispatch(name: &str) -> u8 {\n    match name {\n");
    for tool in TOOLS {
        let _ = writeln!(ops, "        \"{tool}_tool\" => {tool}::run(),");
    }
    ops.push_str("        _ => 0,\n    }\n}\n");
    fixture.write("src/ops/mod.rs", &ops);
    fixture.write(
        "src/ops/alpha/mod.rs",
        "mod limit;\n\npub fn run() -> u8 {\n    limit::cap()\n}\n",
    );
    fixture.write(
        "src/ops/alpha/limit.rs",
        "pub(super) fn cap() -> u8 {\n    1\n}\n\n#[cfg(test)]\nmod tests {\n    fn helper() -> u8 {\n        super::cap()\n    }\n\n    #[test]\n    fn caps_at_one() {\n        assert_eq!(helper(), 1);\n    }\n}\n",
    );
    for tool in &TOOLS[1..] {
        fixture.write(
            &format!("src/ops/{tool}.rs"),
            "pub fn run() -> u8 {\n    2\n}\n",
        );
    }
    for tool in ["alpha", "beta", "gamma"] {
        fixture.write(
            &format!("tests/{tool}_calls.rs"),
            &format!(
                "use demo::tools;\n\n#[test]\nfn calls() {{\n    assert!(tools::call(\"{tool}_tool\") > 0);\n}}\n"
            ),
        );
    }
    fixture.write(
        "tests/version.rs",
        "use demo::tools;\n\n#[test]\nfn version() {\n    assert_eq!(tools::alpha_version(), 1);\n}\n",
    );
    // A table of calls another suite runs: it imports nothing.
    fixture.write(
        "tests/call_table.rs",
        "pub const CALLS: &[&str] = &[\"alpha_tool\"];\n",
    );
    fixture
}

fn paths(rows: &Value) -> Vec<String> {
    rows.as_array()
        .unwrap()
        .iter()
        .map(|row| {
            row["path"]
                .as_str()
                .unwrap_or_else(|| row.as_str().unwrap())
                .to_owned()
        })
        .collect()
}

#[test]
fn suites_naming_a_reaching_dispatch_key_rank_first_and_hub_only_suites_are_a_weak_tail() {
    let fixture = rust_dispatch_crate();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(
        &mut engine,
        "select_tests",
        json!({"files": ["src/ops/alpha/limit.rs"]}),
    )
    .unwrap();
    let tests = paths(&report["tests"]);

    assert_eq!(tests[0], "src/ops/alpha/limit.rs", "{report}");
    let own = &report["tests"][0]["reasons"][0];
    assert_eq!(own["kind"], "in_file_tests", "{report}");
    assert_eq!(
        own["tests"],
        json!(["caps_at_one"]),
        "helpers are not tests: {report}"
    );

    for suite in ["tests/alpha_calls.rs", "tests/call_table.rs"] {
        let row = report["tests"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["path"] == suite)
            .unwrap_or_else(|| panic!("{suite} names alpha_tool: {report}"));
        assert!(
            row["reasons"].as_array().unwrap().iter().any(|reason| {
                reason["kind"] == "dispatch_key"
                    && reason["key"] == "alpha_tool"
                    && reason["hub"] == "src/ops/mod.rs#dispatch"
            }),
            "{report}"
        );
    }
    let weak = paths(&report["weak_tests"]);
    for suite in ["tests/beta_calls.rs", "tests/gamma_calls.rs"] {
        assert!(!tests.contains(&suite.to_owned()), "{report}");
        assert!(
            weak.contains(&suite.to_owned()),
            "listed, not dropped: {report}"
        );
    }
    assert!(
        report["tests"].as_array().unwrap().iter().any(|row| {
            row["path"] == "tests/version.rs" && row["reasons"][0]["kind"] == "dependent"
        }),
        "a call through the hub's file that is not the dispatch stays direct: {report}"
    );
    assert_eq!(report["weak_total"], 2, "{report}");
    assert_eq!(report["selected_total"], 4, "{report}");
    let keys = report["dispatch_keys"].as_array().unwrap();
    assert_eq!(keys.len(), 1, "{report}");
    assert_eq!(keys[0]["key"], "alpha_tool");
    assert_eq!(keys[0]["via"], "src/ops/alpha/mod.rs#run");
}

#[test]
fn a_javascript_switch_dispatch_selects_the_suites_that_name_its_key() {
    let fixture = Fixture::new();
    let mut router = String::new();
    for tool in TOOLS {
        let _ = writeln!(router, "import {{ {tool} }} from './{tool}.js';");
    }
    router.push_str("\nexport function route(name, args) {\n  switch (name) {\n");
    for tool in TOOLS {
        let _ = writeln!(router, "    case '{tool}': return {tool}(args);");
    }
    router.push_str("    default: return null;\n  }\n}\n");
    fixture.write("src/router.js", &router);
    fixture.write(
        "src/alpha.js",
        "import { cap } from './cap.js';\nexport function alpha(args) { return cap(args); }\n",
    );
    fixture.write("src/cap.js", "export function cap(args) { return args; }\n");
    for tool in &TOOLS[1..] {
        fixture.write(
            &format!("src/{tool}.js"),
            &format!("export function {tool}(args) {{ return args; }}\n"),
        );
    }
    for tool in ["alpha", "beta"] {
        fixture.write(
            &format!("tests/{tool}_route.test.js"),
            &format!(
                "import {{ route }} from '../src/router.js';\ntest('{tool}', () => route('{tool}', 1));\n"
            ),
        );
    }
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(
        &mut engine,
        "select_tests",
        json!({"files": ["src/cap.js"]}),
    )
    .unwrap();

    assert_eq!(
        paths(&report["tests"]),
        ["tests/alpha_route.test.js"],
        "{report}"
    );
    assert_eq!(report["tests"][0]["reasons"][0]["kind"], "dispatch_key");
    assert_eq!(report["tests"][0]["reasons"][0]["key"], "alpha");
    assert_eq!(paths(&report["weak_tests"]), ["tests/beta_route.test.js"]);
}

#[test]
fn ranking_within_a_distance_prefers_stronger_evidence_to_the_alphabet() {
    let fixture = Fixture::new();
    fixture.write("src/lib.js", "export const value = 1;\n");
    fixture.write("src/other.js", "export const other = 2;\n");
    fixture.write(
        "tests/a_consumer.test.js",
        "import { value } from '../src/lib.js';\ntest('value', () => value);\n",
    );
    fixture.write(
        "tests/lib.test.js",
        "import { value } from '../src/lib.js';\ntest('lib', () => value);\n",
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(
        &mut engine,
        "select_tests",
        json!({"files": ["src/lib.js"]}),
    )
    .unwrap();

    assert_eq!(
        paths(&report["tests"]),
        ["tests/lib.test.js", "tests/a_consumer.test.js"],
        "a runner name and a dependency outrank a dependency alone: {report}"
    );
    assert_eq!(report["weak_total"], 0, "no hub, no weak tail: {report}");
    assert_eq!(report["dispatch_keys_total"], 0, "{report}");
    assert_eq!(report["status"], "COMPLETE", "{report}");
}

#[test]
fn bounds_and_unindexed_files_are_reported_and_reasons_are_capped() {
    let fixture = Fixture::new();
    let mut imports = String::new();
    for name in ["one", "two", "three", "four"] {
        fixture.write(&format!("src/{name}.js"), "export const x = 1;\n");
        let _ = writeln!(imports, "import * as {name} from '../src/{name}.js';");
    }
    fixture.write(
        "tests/all.test.js",
        &format!("{imports}test('all', () => 1);\n"),
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(
        &mut engine,
        "select_tests",
        json!({"files": ["src/one.js", "src/two.js", "src/three.js", "src/four.js", "src/gone.js"]}),
    )
    .unwrap();
    let row = &report["tests"][0];
    assert_eq!(row["reasons"].as_array().unwrap().len(), 3, "{report}");
    assert_eq!(row["reasons_total"], 4, "{report}");
    assert_eq!(
        report["unindexed_files"],
        json!(["src/gone.js"]),
        "{report}"
    );

    let bounded = tools::call(
        &mut engine,
        "select_tests",
        json!({"files": ["src/one.js"], "max_nodes": 1, "depth": 1}),
    )
    .unwrap();
    assert_eq!(bounded["status"], "COMPLETE", "{bounded}");
    fixture.write(
        "tests/deeper.test.js",
        "import '../tests/all.test.js';\ntest('d', () => 1);\n",
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let cut = tools::call(
        &mut engine,
        "select_tests",
        json!({"files": ["src/one.js"], "depth": 1}),
    )
    .unwrap();
    assert_eq!(cut["status"], "INCOMPLETE", "{cut}");
    assert_eq!(cut["limits"], json!(["max_depth"]), "{cut}");
}
