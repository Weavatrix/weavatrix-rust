use crate::language_fixture::Fixture;
use blazingly_json::json;
use weavatrix_rust::{Weavatrix, tools};

fn write_bridge(fixture: &Fixture) {
    fixture.write(
        "left/a.js",
        "import { b } from './b.js';\nimport { x } from '../right/x.js';\nexport function a() { return b() + x(); }\n",
    );
    fixture.write(
        "left/b.js",
        "import { c } from './c.js';\nexport function b() { return c(); }\n",
    );
    fixture.write("left/c.js", "export function c() { return 1; }\n");
    fixture.write(
        "right/x.js",
        "import { y } from './y.js';\nexport function x() { return y(); }\n",
    );
    fixture.write(
        "right/y.js",
        "import { z } from './z.js';\nexport function y() { return z(); }\n",
    );
    fixture.write("right/z.js", "export function z() { return 2; }\n");
}

fn keys(report: &blazingly_json::Value) -> Vec<String> {
    report["communities"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["community_key"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn list_communities_keeps_two_modules_across_a_single_bridge() {
    let fixture = Fixture::new();
    write_bridge(&fixture);
    fixture.write(
        ".weavatrix/architecture.json",
        r#"{"components":[{"id":"left","paths":["left"]},{"id":"right","paths":["right"]}]}"#,
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(&mut engine, "list_communities", json!({})).unwrap();
    assert_eq!(report["view"], "subsystems");
    let listed = keys(&report);
    assert!(
        listed.iter().any(|key| key == "left") && listed.iter().any(|key| key == "right"),
        "{report}"
    );
    assert!(
        report["communities"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["kind"] == "subsystem"),
        "{report}"
    );
}

#[test]
fn list_communities_does_not_let_a_logger_merge_the_repository() {
    let fixture = Fixture::new();
    fixture.write(
        "log.js",
        "export function log(message) { return message; }\n",
    );
    fixture.write(
        "left/a.js",
        "import { log } from '../log.js';\nimport { b } from './b.js';\nexport function a() { return log(b()); }\n",
    );
    fixture.write(
        "left/b.js",
        "import { log } from '../log.js';\nexport function b() { return log(1); }\n",
    );
    fixture.write(
        "right/x.js",
        "import { log } from '../log.js';\nimport { y } from './y.js';\nexport function x() { return log(y()); }\n",
    );
    fixture.write(
        "right/y.js",
        "import { log } from '../log.js';\nexport function y() { return log(2); }\n",
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(&mut engine, "list_communities", json!({})).unwrap();
    let listed = keys(&report);
    assert!(listed.iter().any(|key| key == "left"), "{report}");
    assert!(listed.iter().any(|key| key == "right"), "{report}");
    assert!(
        report["communities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["kind"] == "utility"),
        "{report}"
    );
}

#[test]
fn list_communities_keeps_keys_when_an_unrelated_group_is_added() {
    let first = Fixture::new();
    write_bridge(&first);
    let mut engine = Weavatrix::open(&first.root).unwrap();
    let before = tools::call(&mut engine, "list_communities", json!({})).unwrap();
    let previous = keys(&before)
        .into_iter()
        .collect::<std::collections::BTreeSet<_>>();
    let second = Fixture::new();
    write_bridge(&second);
    second.write(
        "extra/p.js",
        "import { q } from './q.js';\nexport function p() { return q(); }\n",
    );
    second.write("extra/q.js", "export function q() { return 3; }\n");
    let mut engine = Weavatrix::open(&second.root).unwrap();
    let after = tools::call(&mut engine, "list_communities", json!({})).unwrap();
    let later = keys(&after)
        .into_iter()
        .collect::<std::collections::BTreeSet<_>>();
    assert!(previous.is_subset(&later), "before={before} after={after}");
}

#[test]
fn get_community_reads_a_numeric_string_as_one_community() {
    let fixture = Fixture::new();
    write_bridge(&fixture);
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let selected = tools::call(&mut engine, "get_community", json!({"community_id": "0"})).unwrap();
    assert!(selected["communities"].as_array().is_none(), "{selected}");
    assert_eq!(selected["community_id"], 0);
    assert!(selected["nodes"].as_array().is_some(), "{selected}");
    let numbered = tools::call(&mut engine, "get_community", json!({"community_id": 0})).unwrap();
    assert_eq!(numbered["community_id"], selected["community_id"]);
    assert!(numbered["communities"].as_array().is_none(), "{numbered}");
    let connected = tools::call(
        &mut engine,
        "get_community",
        json!({"view": "connectivity", "community_id": "0"}),
    )
    .unwrap();
    assert!(connected["communities"].as_array().is_none(), "{connected}");
    assert_eq!(connected["community_id"], 0);
    let listed = tools::call(&mut engine, "list_communities", json!({})).unwrap();
    assert!(listed["communities"].as_array().is_some(), "{listed}");
    let invalid = tools::call(
        &mut engine,
        "get_community",
        json!({"community_id": "nope"}),
    )
    .unwrap_err();
    assert!(
        invalid.contains("community_id must be a non-negative integer"),
        "{invalid}"
    );
}

/// Three files in `dir` named `{prefix}1..3`, the first importing the other two.
fn write_cluster(fixture: &Fixture, dir: &str, prefix: &str) {
    fixture.write(
        &format!("{dir}/{prefix}1.js"),
        &format!(
            "import {{ {prefix}2 }} from './{prefix}2.js';\nimport {{ {prefix}3 }} from './{prefix}3.js';\nexport function {prefix}1() {{ return {prefix}2() + {prefix}3(); }}\n"
        ),
    );
    fixture.write(
        &format!("{dir}/{prefix}2.js"),
        &format!(
            "import {{ {prefix}3 }} from './{prefix}3.js';\nexport function {prefix}2() {{ return {prefix}3(); }}\n"
        ),
    );
    fixture.write(
        &format!("{dir}/{prefix}3.js"),
        &format!("export function {prefix}3() {{ return 3; }}\n"),
    );
}

fn sizes(report: &blazingly_json::Value) -> Vec<(String, u64)> {
    report["communities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            (
                item["community_key"].as_str().unwrap().to_owned(),
                item["nodes"].as_u64().unwrap(),
            )
        })
        .collect()
}

#[test]
fn list_communities_reports_an_uncoupled_file_as_isolated_not_as_a_community() {
    let fixture = Fixture::new();
    write_cluster(&fixture, "alpha", "a");
    write_cluster(&fixture, "beta", "b");
    fixture.write("lone/solo.js", "export function solo() { return 0; }\n");
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(&mut engine, "list_communities", json!({})).unwrap();
    assert_eq!(
        sizes(&report),
        vec![("alpha".to_owned(), 3), ("beta".to_owned(), 3)],
        "{report}"
    );
    assert_eq!(report["communities_total"], 2, "{report}");
    assert_eq!(report["isolated"]["files"], 1, "{report}");
    assert_eq!(
        report["isolated"]["sample"],
        json!(["lone/solo.js"]),
        "{report}"
    );
    for (id, (key, size)) in sizes(&report).into_iter().enumerate() {
        let one = tools::call(&mut engine, "get_community", json!({"community_id": id})).unwrap();
        assert_eq!(one["community_key"], key.as_str(), "{one}");
        let files = one["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|node| node["kind"] == "file")
            .count();
        assert_eq!(files as u64, size, "{one}");
    }
}

/// The old projection called every file with three neighbours in two
/// directories a utility and gave it a community of its own, so a file that
/// merely imports from three modules, and every module file it imports,
/// became a one-file community.
#[test]
fn list_communities_does_not_split_a_file_off_for_what_it_imports() {
    let fixture = Fixture::new();
    write_cluster(&fixture, "alpha", "a");
    write_cluster(&fixture, "beta", "b");
    write_cluster(&fixture, "gamma", "g");
    fixture.write(
        "app/main.js",
        "import { a1 } from '../alpha/a1.js';\nimport { b1 } from '../beta/b1.js';\nimport { g1 } from '../gamma/g1.js';\nexport function main() { return a1() + b1() + g1(); }\n",
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(&mut engine, "list_communities", json!({})).unwrap();
    assert_eq!(
        sizes(&report),
        vec![
            ("alpha".to_owned(), 4),
            ("beta".to_owned(), 3),
            ("gamma".to_owned(), 3)
        ],
        "{report}"
    );
    assert!(
        report["communities"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["kind"] == "subsystem"),
        "{report}"
    );
    assert_eq!(report["isolated"]["files"], 0, "{report}");
    let alpha = tools::call(&mut engine, "get_community", json!({"community_id": 0})).unwrap();
    assert!(
        alpha["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|node| node["label"] == "app/main.js"),
        "{alpha}"
    );
}

#[test]
fn list_communities_is_stable_across_write_order() {
    let left_first = Fixture::new();
    write_bridge(&left_first);
    let right_first = Fixture::new();
    right_first.write("right/z.js", "export function z() { return 2; }\n");
    write_bridge(&right_first);
    let mut first = Weavatrix::open(&left_first.root).unwrap();
    let mut second = Weavatrix::open(&right_first.root).unwrap();
    let a = tools::call(&mut first, "list_communities", json!({})).unwrap();
    let b = tools::call(&mut second, "list_communities", json!({})).unwrap();
    assert_eq!(a["communities"], b["communities"]);
}
