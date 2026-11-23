//! What every answer and every tool schema share: a compact
//! `repository_context` and one-line envelope arguments whose full meaning is
//! the server instructions a host sends once.

use crate::support::GitFixture;
use blazingly_json::{Value, json};
use weavatrix_rust::{Weavatrix, tools};

fn repository() -> GitFixture {
    let fixture = GitFixture::new();
    fixture.write(
        "src/index.js",
        "import { helper } from './util.js';\nexport function main() { return helper(1); }\n",
    );
    fixture.write(
        "src/util.js",
        "export function helper(value) { return value; }\n",
    );
    fixture.commit("init");
    fixture
}

fn keys(context: &Value) -> Vec<&str> {
    let mut keys = context
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect::<Vec<_>>();
    keys.sort_unstable();
    keys
}

#[test]
fn a_default_answer_names_its_root_and_an_abbreviated_head_only() {
    let fixture = repository();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let stats = tools::call(&mut engine, "graph_stats", json!({})).unwrap();
    let full_head = stats["repository_context"]["git_head"].as_str().unwrap();
    assert_eq!(full_head.len(), 40, "{stats}");

    for (tool, args) in [
        ("module_map", json!({})),
        ("get_node", json!({"label": "helper"})),
        ("get_neighbors", json!({"label": "helper"})),
    ] {
        let answer = tools::call(&mut engine, tool, args).unwrap();
        let context = &answer["repository_context"];
        assert_eq!(keys(context), ["head", "root"], "{tool}: {answer}");
        assert_eq!(context["root"], stats["repository_context"]["root"]);
        assert_eq!(context["head"], &full_head[..12], "{tool}: {answer}");
    }
}

#[test]
fn full_detail_and_identity_tools_carry_the_whole_block_without_repeating_a_revision() {
    let fixture = repository();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let full = tools::call(
        &mut engine,
        "get_neighbors",
        json!({"label": "helper", "response_detail": "full"}),
    )
    .unwrap();
    assert_eq!(
        keys(&full["repository_context"]),
        ["git_head", "graph_age_seconds", "root", "scan_revision"],
        "{full}"
    );

    // graph_stats prints the scan revision as revision, so the block does not.
    let stats = tools::call(&mut engine, "graph_stats", json!({})).unwrap();
    assert_eq!(
        keys(&stats["repository_context"]),
        ["git_head", "graph_age_seconds", "root"],
        "{stats}"
    );
    assert_eq!(
        stats["revision"],
        full["repository_context"]["scan_revision"]
    );

    let known = tools::call(&mut engine, "list_known_repos", json!({})).unwrap();
    assert_eq!(
        known["repository_context"]["scan_revision"], stats["revision"],
        "{known}"
    );
}

#[test]
fn revision_keyed_tools_keep_the_scan_revision_their_evidence_names() {
    let fixture = repository();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let revision = tools::call(&mut engine, "graph_stats", json!({})).unwrap()["revision"].clone();
    let audit = tools::call(&mut engine, "run_audit", json!({"category": "tests"})).unwrap();
    let context = &audit["repository_context"];
    assert_eq!(keys(context), ["head", "root", "scan_revision"], "{audit}");
    assert_eq!(context["scan_revision"], revision);
}

#[test]
fn envelope_arguments_are_one_line_each_and_explained_once() {
    let catalog = tools::catalog();
    let instructions = tools::server_instructions();
    for name in [
        "output_format",
        "expected_repository",
        "repository",
        "agent",
    ] {
        assert!(instructions.contains(name), "{name} is not explained");
        for tool in &catalog {
            let field = &tool.input_schema["properties"][name];
            let description = field["description"].as_str().unwrap();
            assert!(
                description.len() <= 60,
                "{}.{name}: {description}",
                tool.name
            );
        }
    }
    for tool in &catalog {
        let output = &tool.input_schema["properties"]["output_format"];
        assert_eq!(output["enum"], json!(["text", "json", "structured"]));
        assert_eq!(output["default"], "json");
    }
    assert!(instructions.contains("repository_context"));
    assert!(instructions.contains("scan_revision"));
}
