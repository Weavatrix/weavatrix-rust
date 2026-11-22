//! Symbol ids encode their start line. A declaration that only moved must
//! not be reported as removed and added by the snapshot comparisons.

#![cfg(feature = "git")]

use crate::support::GitFixture;
use blazingly_json::{Value, json};
use weavatrix_rust::{Weavatrix, tools};

const BASE: &str = "pub struct A;\npub struct B;\n\
impl A {\n    pub fn new() -> Self { A }\n}\n\
impl B {\n    pub fn new() -> Self { B }\n}\n\
pub fn keep() -> u32 { helper() }\n\
pub fn helper() -> u32 { 1 }\n\
pub fn edited() -> u32 { 1 }\n";

/// Two lines inserted on top, `edited` rewritten, `born` added.
fn head() -> String {
    let edited = BASE.replace("edited() -> u32 { 1 }", "edited() -> u32 { 2 }");
    format!("// one\n// two\n{edited}pub fn born() {{}}\n")
}

fn symbol_ids(rows: &Value) -> Vec<String> {
    rows.as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row["id"].as_str())
        .filter(|id| id.starts_with("symbol:"))
        .map(str::to_owned)
        .collect()
}

#[test]
fn graph_diff_reports_a_line_shift_as_a_shift_not_as_churn() {
    let fixture = GitFixture::new();
    fixture.write("src/lib.rs", BASE);
    fixture.commit("baseline");
    fixture.write("src/lib.rs", &head());
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let diff = tools::call(
        &mut engine,
        "graph_diff",
        json!({"base_ref": "HEAD", "detail": "edges", "max_results": 100}),
    )
    .unwrap();

    assert_eq!(
        symbol_ids(&diff["nodes"]["removed"]),
        Vec::<String>::new(),
        "{diff}"
    );
    assert_eq!(
        symbol_ids(&diff["nodes"]["added"]),
        ["symbol:src/lib.rs#function:born@14:8"],
        "{diff}"
    );
    let changed = diff["nodes"]["changed"].as_array().unwrap();
    let edited = changed
        .iter()
        .find(|row| row["after"]["label"] == "edited")
        .expect("the rewritten body is a modification");
    assert_eq!(edited["matched_by"], "line_free_id");
    assert_eq!(
        edited["before"]["id"],
        "symbol:src/lib.rs#function:edited@11:8"
    );
    assert_eq!(
        edited["after"]["id"],
        "symbol:src/lib.rs#function:edited@13:8"
    );
    assert!(
        changed.iter().all(|row| row["after"]["label"] != "keep"
            && row["after"]["label"] != "new"
            && row["after"]["label"] != "helper"),
        "moved declarations are not modifications: {diff}"
    );
    // A, B, both `new`, keep and helper.
    assert_eq!(diff["relocations"]["nodes_line_shifted"], 6, "{diff}");
    assert!(
        diff["edges"]["removed"]
            .as_array()
            .unwrap()
            .iter()
            .all(|edge| edge["kind"] != "calls"),
        "keep -> helper only moved: {diff}"
    );
    assert!(diff["relocations"]["edges_line_shifted"].as_u64().unwrap() >= 1);
}

#[test]
fn an_identical_declaration_moved_to_another_file_is_a_move() {
    let fixture = GitFixture::new();
    fixture.write("src/lib.rs", "mod a;\nmod b;\n");
    fixture.write(
        "src/a.rs",
        "pub fn stays() {}\npub fn travels(x: u32) -> u32 { x * 7 }\n",
    );
    fixture.write("src/b.rs", "pub fn other() {}\n");
    fixture.commit("baseline");
    fixture.write("src/a.rs", "pub fn stays() {}\n");
    fixture.write(
        "src/b.rs",
        "pub fn other() {}\n\npub fn travels(x: u32) -> u32 { x * 7 }\n",
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();

    let diff = tools::call(&mut engine, "graph_diff", json!({"base_ref": "HEAD"})).unwrap();
    assert_eq!(diff["relocations"]["nodes_moved"], 1, "{diff}");
    let moved = &diff["nodes"]["moved"][0];
    assert_eq!(moved["change"], "moved");
    assert_eq!(moved["before"]["file"], "src/a.rs");
    assert_eq!(moved["after"]["file"], "src/b.rs");
    assert_eq!(
        symbol_ids(&diff["nodes"]["removed"]),
        Vec::<String>::new(),
        "{diff}"
    );
    assert_eq!(
        symbol_ids(&diff["nodes"]["added"]),
        Vec::<String>::new(),
        "{diff}"
    );

    let impact = tools::call(
        &mut engine,
        "change_impact",
        json!({"base_ref": "HEAD", "include_line_shifts": true}),
    )
    .unwrap();
    let rows = impact["changed_symbols"].as_array().unwrap();
    assert!(
        rows.iter()
            .any(|row| row["label"] == "travels" && row["change"] == "relocated"),
        "{impact}"
    );
    assert!(
        rows.iter()
            .all(|row| row["change"] != "removed" && row["change"] != "added"),
        "{impact}"
    );
}

#[test]
fn change_impact_pairs_namesakes_in_order_of_occurrence() {
    let fixture = GitFixture::new();
    fixture.write("src/lib.rs", BASE);
    fixture.commit("baseline");
    fixture.write("src/lib.rs", &head());
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let impact = tools::call(
        &mut engine,
        "change_impact",
        json!({"base_ref": "HEAD", "include_line_shifts": true, "max_changed_symbols": 100}),
    )
    .unwrap();
    let counts = &impact["change_counts"];
    assert_eq!(counts["removed"], Value::Null, "{impact}");
    assert_eq!(counts["added"], 1, "only born is new: {impact}");
    assert_eq!(counts["body"], 1, "only edited changed: {impact}");
    assert_eq!(counts["line_shift"], 6, "{impact}");
    let news = impact["changed_symbols"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["label"] == "new")
        .map(|row| row["change"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(news, ["line_shift", "line_shift"], "{impact}");
}
