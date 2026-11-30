//! `shortest_path` runs under an edge budget and a hop limit. The default budget
//! must reach a path that exists, and a search a bound ended must say which
//! bound, how much was examined, and which parameter to raise.

use crate::language_fixture::Fixture;
use blazingly_json::{Value, json};
use weavatrix_rust::{Weavatrix, tools};

/// `hub` calls `fan` filler functions and, last, the start of a three-call
/// chain `mid` -> `deep` -> `target`. The filler alone is more edges than the
/// former default budget of 4096.
fn wide_fan_out(fan: usize) -> Fixture {
    let fixture = Fixture::new();
    let mut calls = (0..fan).map(|n| format!("f{n}();")).collect::<Vec<_>>();
    calls.push("mid();".to_owned());
    let mut lines = (0..fan)
        .map(|n| format!("function f{n}() {{ return {n}; }}"))
        .collect::<Vec<_>>();
    lines.push("function mid() { return deep(); }".to_owned());
    lines.push("function deep() { return target(); }".to_owned());
    lines.push("function target() { return 1; }".to_owned());
    lines.push(format!("export function hub() {{ {} }}", calls.join(" ")));
    fixture.write("src/fan.js", &lines.join("\n"));
    fixture
}

fn find(engine: &mut Weavatrix, max_edges: Option<u64>) -> Value {
    let mut arguments = json!({"source": "hub", "target": "target", "path_kind": "calls"});
    if let (Some(base), Some(budget)) = (arguments.as_object_mut(), max_edges) {
        base.insert("max_edges".to_owned(), json!(budget));
    }
    tools::call(engine, "shortest_path", arguments).unwrap()
}

fn detail(report: &Value) -> &str {
    report["stop_detail"].as_str().unwrap_or("")
}

#[test]
fn the_default_edge_budget_reaches_a_path_behind_a_wide_fan_out() {
    let fixture = wide_fan_out(4500);
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = find(&mut engine, None);
    assert_eq!(report["found"], true, "{}", detail(&report));
    assert_eq!(report["hops"], 3);
    assert_eq!(report["evidence_completeness"], "COMPLETE");
    assert_eq!(report["stop_reason"], "COMPLETE");
    assert!(
        report["edges_examined"].as_u64().unwrap() > 4096,
        "the fan-out must be more than the former default budget: {report}"
    );
    assert_eq!(report["max_edges"], 1_000_000);
}

#[test]
fn a_search_cut_by_max_edges_names_the_bound_and_the_parameter_to_raise() {
    let fixture = wide_fan_out(300);
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let cut = find(&mut engine, Some(100));
    assert_eq!(cut["found"], false);
    assert_eq!(cut["bounded_out"], true);
    assert_eq!(cut["stop_reason"], "MAX_EDGES");
    assert_eq!(cut["edges_examined"], 100);
    let text = detail(&cut);
    assert!(text.contains("stopped at max_edges 100"), "{cut}");
    assert!(text.contains("examining 100 edges"), "{cut}");
    assert!(text.contains("Raise max_edges"), "{cut}");
    assert!(text.contains("not evidence that no path exists"), "{cut}");
    let raised = find(&mut engine, Some(800));
    assert_eq!(raised["found"], true, "{raised}");
    assert!(raised.get("stop_detail").is_none(), "{raised}");
}

fn chain() -> Fixture {
    let fixture = Fixture::new();
    fixture.write(
        "src/a.js",
        "import { b } from './b.js';\nexport function a() { return b(); }\n",
    );
    fixture.write("src/b.js", "export function b() { return 1; }\n");
    fixture.write("src/c.js", "export function c() { return 2; }\n");
    fixture
}

#[test]
fn a_search_cut_by_max_hops_names_the_bound_and_the_parameter_to_raise() {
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
        json!({"source": "a", "target": "c", "max_hops": 1, "path_kind": "calls"}),
    )
    .unwrap();
    assert_eq!(cut["found"], false);
    assert_eq!(cut["stop_reason"], "MAX_HOPS");
    let text = detail(&cut);
    assert!(text.contains("stopped at max_hops 1"), "{cut}");
    assert!(text.contains("Raise max_hops"), "{cut}");
    assert!(text.contains("not evidence that no path exists"), "{cut}");
}

#[test]
fn a_complete_search_without_a_path_says_no_path_exists() {
    let fixture = chain();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let none = tools::call(
        &mut engine,
        "shortest_path",
        json!({"source": "src/b.js", "target": "src/a.js", "path_kind": "dependency"}),
    )
    .unwrap();
    assert_eq!(none["found"], false);
    assert_eq!(none["bounded_out"], false);
    assert_eq!(none["evidence_completeness"], "COMPLETE");
    assert!(detail(&none).starts_with("No path exists"), "{none}");
    assert!(none["edges_examined"].as_u64().is_some(), "{none}");
}

#[test]
fn a_search_that_ran_out_of_edges_on_the_last_one_is_not_cut() {
    let fixture = chain();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let args = json!({"source": "src/a.js", "target": "src/c.js"});
    let open = tools::call(&mut engine, "shortest_path", args.clone()).unwrap();
    assert_eq!(open["found"], false);
    assert_eq!(open["stop_reason"], "COMPLETE", "{open}");
    let examined = open["edges_examined"].as_u64().unwrap();
    assert!(examined >= 1, "{open}");
    let mut exact = args;
    exact["max_edges"] = json!(examined);
    let report = tools::call(&mut engine, "shortest_path", exact).unwrap();
    assert_eq!(report["stop_reason"], "COMPLETE", "{report}");
    assert_eq!(report["bounded_out"], false, "{report}");
    assert_eq!(report["evidence_completeness"], "COMPLETE", "{report}");
}

#[test]
fn nodes_at_the_hop_limit_with_nothing_left_to_follow_do_not_cut_the_search() {
    let fixture = chain();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(
        &mut engine,
        "shortest_path",
        json!({"source": "a", "target": "c", "max_hops": 1, "path_kind": "calls"}),
    )
    .unwrap();
    assert_eq!(report["found"], false);
    assert_eq!(report["stop_reason"], "COMPLETE", "{report}");
    assert_eq!(report["bounded_out"], false, "{report}");
}

#[test]
fn the_schema_and_description_state_the_defaults_the_code_applies() {
    let fixture = chain();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(
        &mut engine,
        "shortest_path",
        json!({"source": "a", "target": "b"}),
    )
    .unwrap();
    let tool = tools::catalog()
        .into_iter()
        .find(|tool| tool.name == "shortest_path")
        .unwrap();
    let schema = &tool.input_schema["properties"];
    assert_eq!(schema["max_edges"]["default"], report["max_edges"]);
    assert_eq!(schema["max_hops"]["default"], report["max_hops"]);
    assert_eq!(schema["max_edges"]["minimum"], 1);
    let refused = tools::call(
        &mut engine,
        "shortest_path",
        json!({"source": "a", "target": "b", "max_edges": 0}),
    )
    .unwrap_err();
    assert!(refused.contains("at least 1"), "{refused}");
    let default = report["max_edges"].as_u64().unwrap().to_string();
    assert!(tool.description.contains(&default), "{}", tool.description);
    assert!(!tool.description.contains("4096"), "{}", tool.description);
}
