//! `find_dead_code`: functions named as values, files compiled into a source
//! file, strongest-first cuts, bounded entry points, and unused functions
//! inside reachable files.

use crate::language_fixture::Fixture;
use blazingly_json::{Value, json};
use weavatrix_rust::{Weavatrix, tools};

fn review(fixture: &Fixture, args: Value) -> Value {
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    tools::call(&mut engine, "find_dead_code", args).unwrap()
}

fn candidates(report: &Value) -> Vec<(u64, String)> {
    report["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            (
                item["confidence_score"].as_u64().unwrap(),
                item["node"]["label"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn a_function_named_as_a_value_is_used() {
    let fixture = Fixture::new();
    fixture.write("package.json", r#"{"name":"page","main":"src/index.js"}"#);
    fixture.write(
        "src/index.js",
        "import { first, second } from './retry.js';\nfirst();\nsecond();\n\
         function onClick() { return 1; }\nfunction assigned() { return 2; }\n\
         function inObject() { return 3; }\nfunction shorthand() { return 4; }\n\
         function listed() { return 5; }\nfunction chosen() { return 6; }\n\
         function neverUsed() { return 7; }\n\
         document.addEventListener('click', onClick);\nlet handler;\nhandler = assigned;\n\
         const table = { run: inObject, shorthand, neverUsed: 1 };\n\
         const pick = handler ? chosen : null;\nexport { listed, table, pick };\n",
    );
    // Same-named local helpers: a use of `fn` names no single one of them.
    fixture.write(
        "src/retry.js",
        "function retry(job) { return job(); }\n\
         export function first() { const fn = () => 1; return retry(fn); }\n\
         export function second() { const fn = () => 2; return retry(fn); }\n",
    );
    let found = candidates(&review(&fixture, json!({"min_confidence": 0})));
    assert_eq!(found, [(85, "neverUsed".to_owned())], "{found:?}");
}

#[test]
fn top_n_cuts_the_weakest_tier_first() {
    let fixture = Fixture::new();
    fixture.write("package.json", r#"{"name":"app","main":"src/index.js"}"#);
    fixture.write(
        "src/index.js",
        "function lonely() { return 1; }\nexport const boot = () => 2;\n",
    );
    for name in ["a", "b", "c"] {
        fixture.write(&format!("src/orphan_{name}.js"), "export const x = 1;\n");
    }
    let report = review(&fixture, json!({"top_n": 1}));
    assert_eq!(candidates(&report), [(85, "lonely".to_owned())]);
    assert_eq!(report["total_candidates"], 4);
    let all = candidates(&review(&fixture, json!({})));
    let scores = all.iter().map(|(score, _)| *score).collect::<Vec<_>>();
    assert_eq!(scores, [85, 25, 25, 25], "{all:?}");
    let files = all.iter().skip(1).map(|(_, label)| label.as_str());
    assert!(files.eq(["src/orphan_a.js", "src/orphan_b.js", "src/orphan_c.js"]));
}

#[test]
fn entry_points_are_a_count_and_a_sample_under_path() {
    let fixture = Fixture::new();
    let scripts = (0..12)
        .map(|index| format!("\"t{index}\": \"node tools/t{index}.js\""))
        .collect::<Vec<_>>()
        .join(",");
    fixture.write(
        "package.json",
        &format!(r#"{{"name":"app","main":"src/index.js","scripts":{{{scripts}}}}}"#),
    );
    fixture.write("src/index.js", "export const boot = () => 1;\n");
    for index in 0..12 {
        fixture.write(&format!("tools/t{index}.js"), "export const run = 1;\n");
    }
    let report = review(&fixture, json!({}));
    assert_eq!(report["entry_point_count"], 13);
    assert_eq!(report["entry_points"].as_array().unwrap().len(), 10);
    let scoped = review(&fixture, json!({"path": "src"}));
    assert_eq!(scoped["entry_point_count"], 13);
    assert_eq!(scoped["entry_points"], json!(["file:src/index.js"]));
}

#[cfg(feature = "lang-rust")]
fn rust_crate() -> Fixture {
    let fixture = Fixture::new();
    fixture.write(
        "Cargo.toml",
        "[package]\nname = \"fx\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    fixture.write(
        "src/main.rs",
        "mod helpers;\n\nconst PAGE: &str = include_str!(\"assets/page.js\");\n\
         static LOGO: &[u8] = include_bytes!(\"../static/schema.json\");\n\n\
         fn main() {\n    helpers::used();\n    helpers::apply(helpers::mapper);\n    \
         println!(\"{} {}\", PAGE.len(), LOGO.len());\n}\n",
    );
    fixture.write(
        "src/helpers.rs",
        "pub fn used() { apply(callback); }\n\
         pub fn apply(f: fn(u8) -> u8) -> u8 { f(1) }\n\
         pub fn mapper(value: u8) -> u8 { value }\n\
         fn callback(value: u8) -> u8 { value }\n\
         fn unused_private() -> u32 { 7 }\n\
         pub(crate) fn unused_crate() -> u32 { 8 }\n\
         pub fn unused_public() -> u32 { 9 }\n\
         fn recursive(n: u32) -> u32 { if n == 0 { 0 } else { recursive(n - 1) } }\n\
         #[cfg(test)]\nmod tests {\n    #[test]\n    fn checks() {}\n}\n",
    );
    fixture.write(
        "src/assets/page.js",
        "(function () {\n  function release() { return 1; }\n  \
         document.addEventListener('pointerup', release);\n})();\n",
    );
    fixture.write("static/schema.json", "{\"type\": \"object\"}\n");
    fixture
}

#[cfg(feature = "lang-rust")]
#[test]
fn a_file_compiled_into_a_source_file_is_reachable() {
    let fixture = rust_crate();
    let snapshot = weavatrix_rust::Analyzer::default()
        .analyze(&fixture.root)
        .unwrap();
    for target in ["file:src/assets/page.js", "file:static/schema.json"] {
        let edge = snapshot
            .edges
            .iter()
            .find(|edge| {
                edge.source.as_str() == "file:src/main.rs" && edge.target.as_str() == target
            })
            .unwrap_or_else(|| panic!("src/main.rs embeds {target}"));
        assert_eq!(edge.kind, weavatrix_rust::EdgeKind::Imports);
        let detail = edge.provenance.detail.as_deref().unwrap_or_default();
        assert!(
            detail.starts_with("repository file embedded at compile time"),
            "{detail}"
        );
    }
    let found = candidates(&review(&fixture, json!({"min_confidence": 0})));
    assert!(
        found
            .iter()
            .all(|(_, label)| !label.contains("page.js") && label != "release"),
        "{found:?}"
    );
}

#[cfg(feature = "lang-rust")]
#[test]
fn an_unused_function_in_a_reachable_file_is_reported_by_risk() {
    let fixture = rust_crate();
    let found = candidates(&review(&fixture, json!({"min_confidence": 0})));
    assert_eq!(
        found,
        [
            (85, "recursive".to_owned()),
            (85, "unused_crate".to_owned()),
            (85, "unused_private".to_owned()),
            (25, "unused_public".to_owned()),
        ],
        "callers, passed values, main, tests and the crate root stay out"
    );
    let with_tests = candidates(&review(
        &fixture,
        json!({"min_confidence": 0, "include_tests": true}),
    ));
    assert!(
        with_tests.iter().all(|(_, label)| label != "checks"),
        "{with_tests:?}"
    );
}
