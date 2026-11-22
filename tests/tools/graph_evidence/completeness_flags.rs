//! A completeness flag claims COMPLETE only when no bound cut the answer and
//! no known extraction limit applies to the seed; every cut or limit is named.

use crate::language_fixture::Fixture;
use blazingly_json::{Value, json};
use weavatrix_rust::{Weavatrix, tools};

fn limits(report: &Value) -> Vec<&str> {
    report["limits"]
        .as_array()
        .map(|items| items.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

fn symbol_id(engine: &Weavatrix, file: &str, label: &str) -> String {
    engine
        .state()
        .graph()
        .nodes()
        .iter()
        .find(|node| {
            node.label == label && node.span.as_ref().is_some_and(|span| span.file == file)
        })
        .unwrap_or_else(|| panic!("{label} in {file}"))
        .id
        .to_string()
}

#[cfg(feature = "lang-rust")]
#[test]
fn rust_seeds_with_known_extraction_limits_are_incomplete_and_plain_ones_stay_complete() {
    let fixture = Fixture::new();
    fixture.write(
        "src/lib.rs",
        "mod store;\nmod twins;\n\npub fn run() -> u8 {\n    twins::pick() + helper()\n}\n\nfn helper() -> u8 {\n    1\n}\n",
    );
    fixture.write(
        "src/twins.rs",
        "#[cfg(feature = \"a\")]\npub fn pick() -> u8 {\n    1\n}\n\n#[cfg(not(feature = \"a\"))]\npub fn pick() -> u8 {\n    2\n}\n",
    );
    fixture.write(
        "src/store.rs",
        "pub struct Store;\n\nimpl Store {\n    pub fn size(&self) -> u8 {\n        1\n    }\n}\n",
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();

    let plain = tools::call(&mut engine, "get_dependents", json!({"label": "helper"})).unwrap();
    assert_eq!(plain["evidence_completeness"], "COMPLETE", "{plain}");
    assert!(plain.get("limits").is_none(), "{plain}");

    let twin = symbol_id(&engine, "src/twins.rs", "pick");
    let report = tools::call(&mut engine, "get_dependents", json!({"label": twin})).unwrap();
    assert_eq!(report["evidence_completeness"], "INCOMPLETE", "{report}");
    assert_eq!(report["stop_reason"], "COMPLETE", "no bound cut the walk");
    assert_eq!(limits(&report), vec!["same_name_twin"], "{report}");

    let method = symbol_id(&engine, "src/store.rs", "size");
    let references = tools::call(&mut engine, "find_references", json!({"label": method})).unwrap();
    assert_eq!(references["state"], "RESOLVED", "{references}");
    assert_eq!(
        references["evidence_completeness"], "INCOMPLETE",
        "{references}"
    );
    assert!(
        limits(&references).contains(&"receiver_calls_partial"),
        "{references}"
    );
}

#[cfg(feature = "lang-rust")]
#[test]
fn an_unlinked_in_file_caller_is_named_with_its_line() {
    let fixture = Fixture::new();
    let source = "pub fn score(x: u8) -> u8 {\n    x + 1\n}\n\n#[cfg(test)]\nmod tests {\n    use super::score;\n\n    #[test]\n    fn scores() {\n        assert_eq!(score(1), 2);\n    }\n}\n";
    fixture.write("src/lib.rs", source);
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(&mut engine, "get_dependents", json!({"label": "score"})).unwrap();
    let lines = source.lines().collect::<Vec<_>>();
    match report["evidence_completeness"].as_str() {
        // The caller is not an edge: the flag says so and points at it.
        Some("INCOMPLETE") => {
            assert!(limits(&report).contains(&"unlinked_call_sites"), "{report}");
            for site in report["unlinked_call_sites"]["listed"].as_array().unwrap() {
                let line = site.as_str().unwrap().rsplit_once(':').unwrap().1;
                let text = lines[line.parse::<usize>().unwrap() - 1];
                assert!(text.contains("score("), "{site} is not a call: {text}");
            }
        }
        // The caller is an edge: the answer lists it.
        Some("COMPLETE") => assert!(report.to_string().contains("scores"), "{report}"),
        other => panic!("unexpected completeness {other:?}: {report}"),
    }
}

#[test]
fn bounds_that_cut_an_answer_are_counted_and_named() {
    let fixture = Fixture::new();
    fixture.write(
        "src/app.js",
        "export function f() {\n  try { g(); } catch {}\n  try { g(); } catch {}\n}\nfunction g() {}\n",
    );
    fixture.write(
        "docs/arch.md",
        "# Arch\n\n```mermaid\nflowchart LR\n  A --> B --> C\n```\n",
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();

    let trace = "Error: boom\n    at f (src/app.js:2:9)\n    at g (src/app.js:5:1)\n    at f (src/app.js:3:9)\n";
    let cut = tools::call(
        &mut engine,
        "map_stacktrace",
        json!({"text": trace, "max_frames": 2}),
    )
    .unwrap();
    assert_eq!(cut["status"], "INCOMPLETE", "{cut}");
    assert_eq!(cut["total_frames"], 3, "{cut}");
    assert_eq!(cut["omitted_frames"], 1, "{cut}");
    assert_eq!(limits(&cut), vec!["max_frames"], "{cut}");
    let whole = tools::call(&mut engine, "map_stacktrace", json!({"text": trace})).unwrap();
    assert_eq!(whole["status"], "COMPLETE", "{whole}");
    assert!(whole.get("limits").is_none(), "{whole}");

    let audit = tools::call(
        &mut engine,
        "run_audit",
        json!({"category": "runtime", "max_findings": 0}),
    )
    .unwrap();
    let runtime = &audit["runtime_report"];
    assert!(runtime["findings_total"].as_u64().unwrap() >= 1, "{audit}");
    assert_eq!(runtime["status"], "REVIEW", "{audit}");
    assert_eq!(runtime["truncated"], true, "{audit}");
    assert_eq!(audit["status"], "REVIEW", "{audit}");

    let diagram = tools::call(
        &mut engine,
        "diagram_context",
        json!({"label": "B", "max_related": 1}),
    )
    .unwrap();
    assert_eq!(diagram["bounds"]["found"], 2, "{diagram}");
    assert_eq!(diagram["bounds"]["shown"], 1, "{diagram}");
    assert_eq!(diagram["bounds"]["truncated"], true, "{diagram}");
    assert_eq!(
        diagram["bounds"]["reasons"],
        json!(["max_related"]),
        "{diagram}"
    );
}

#[test]
fn a_shortest_path_cut_by_max_edges_is_incomplete() {
    let fixture = Fixture::new();
    fixture.write(
        "src/a.js",
        "import { b } from './b.js';\nexport function a() { return b(); }\n",
    );
    fixture.write(
        "src/b.js",
        "import { c } from './c.js';\nexport function b() { return c(); }\n",
    );
    fixture.write("src/c.js", "export function c() { return 1; }\n");
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let cut = tools::call(
        &mut engine,
        "shortest_path",
        json!({"source": "src/a.js", "target": "src/c.js", "max_edges": 1}),
    )
    .unwrap();
    assert_eq!(cut["found"], false, "{cut}");
    assert_eq!(cut["evidence_completeness"], "INCOMPLETE", "{cut}");
    assert_eq!(limits(&cut), vec!["max_edges"], "{cut}");
    let whole = tools::call(
        &mut engine,
        "shortest_path",
        json!({"source": "src/a.js", "target": "src/c.js"}),
    )
    .unwrap();
    assert_eq!(whole["found"], true, "{whole}");
    assert_eq!(whole["evidence_completeness"], "COMPLETE", "{whole}");
}
