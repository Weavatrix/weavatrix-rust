//! `dify_context` regressions: downstream consumers, exact section bounds,
//! Dify-only label resolution, node-exact fragments, and whole-app context.

use crate::dify_support::{Fixture, dump, engine};
use blazingly_json::{Value, json};
use weavatrix_rust::{Weavatrix, tools};

fn context(engine: &mut Weavatrix, args: Value) -> Value {
    tools::call(engine, "dify_context", args).unwrap()
}

fn node_id(engine: &Weavatrix, label: &str, file: &str) -> String {
    engine
        .state()
        .graph()
        .nodes()
        .iter()
        .find(|node| {
            node.label == label
                && node.kind.as_str() == "dify.node"
                && node
                    .span
                    .as_ref()
                    .is_some_and(|span| span.file.contains(file))
        })
        .unwrap_or_else(|| panic!("{label} in {file}"))
        .id
        .as_str()
        .to_owned()
}

fn consumer_labels(report: &Value) -> Vec<String> {
    report["consumers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["label"].as_str().unwrap().to_owned())
        .collect()
}

fn relations_of(report: &Value, label: &str) -> Vec<String> {
    report["consumers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["label"] == label)
        .unwrap_or_else(|| panic!("{label} in {}", dump(report)))["relations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn consumers_are_downstream_nodes_whatever_the_task() {
    let (_fixture, mut engine) = engine();
    let llm = node_id(&engine, "LLM", "llm-simple");
    let start = node_id(&engine, "Start", "llm-simple");
    let end = node_id(&engine, "End", "llm-simple");
    for task in [None, Some("swap the model"), Some("impact")] {
        let args = task.map_or_else(
            || json!({"label": llm.as_str()}),
            |task| json!({"label": llm.as_str(), "task": task}),
        );
        let report = context(&mut engine, args);
        assert_eq!(consumer_labels(&report), ["End"], "{}", dump(&report));
        let relations = relations_of(&report, "End");
        assert!(relations.contains(&"flows_to".to_owned()), "{relations:?}");
        assert!(relations.contains(&"depends_on_output".to_owned()));
        assert_eq!(report["bounds"]["sections"]["consumers"]["found"], 1);
    }
    let report = context(&mut engine, json!({"label": start.as_str()}));
    assert_eq!(consumer_labels(&report), ["LLM"], "{}", dump(&report));
    let report = context(&mut engine, json!({"label": end.as_str()}));
    assert!(consumer_labels(&report).is_empty(), "{}", dump(&report));
}

#[test]
fn a_variable_writer_is_consumed_by_its_readers() {
    let (_fixture, mut engine) = engine();
    let report = context(&mut engine, json!({"label": "Remember"}));
    assert_eq!(consumer_labels(&report), ["Answer"], "{}", dump(&report));
    let relations = relations_of(&report, "Answer");
    assert!(relations.contains(&"flows_to".to_owned()), "{relations:?}");
    assert!(relations.contains(&"depends_on_output".to_owned()));
    assert_eq!(
        report["consumers"][0]["via"],
        json!(["conversation:message"])
    );
    let answer = context(&mut engine, json!({"label": "Answer", "task": "delete"}));
    assert!(consumer_labels(&answer).is_empty(), "{}", dump(&answer));
}

#[test]
fn bounds_are_exact_per_section() {
    let (_fixture, mut engine) = engine();
    let full = context(&mut engine, json!({"label": "Each Item"}));
    let sections = ["dependencies", "variables", "consumers"];
    let largest = sections
        .iter()
        .map(|name| full["bounds"]["sections"][*name]["found"].as_u64().unwrap())
        .max()
        .unwrap();
    assert!(largest >= 2, "{}", dump(&full));
    let exact = context(
        &mut engine,
        json!({"label": "Each Item", "max_related": largest}),
    );
    assert_eq!(exact["bounds"]["truncated"], false, "{}", dump(&exact));
    assert_eq!(exact["bounds"]["found"], exact["bounds"]["shown"]);
    let cut = context(&mut engine, json!({"label": "Each Item", "max_related": 1}));
    let bounds = &cut["bounds"];
    assert_eq!(bounds["truncated"], true, "{}", dump(&cut));
    assert_eq!(bounds["complete"], false);
    assert_eq!(bounds["reasons"], json!(["max_related"]));
    let mut found = 0;
    let mut shown = 0;
    for name in sections {
        let section = &bounds["sections"][name];
        let listed = cut[name].as_array().unwrap().len() as u64;
        assert_eq!(section["shown"].as_u64().unwrap(), listed, "{name}");
        assert_eq!(section["found"], full["bounds"]["sections"][name]["found"]);
        let section_cut = section["found"].as_u64().unwrap() > listed;
        assert_eq!(section["truncated"], section_cut, "{name}");
        found += section["found"].as_u64().unwrap();
        shown += listed;
    }
    assert_eq!(bounds["found"].as_u64().unwrap(), found);
    assert_eq!(bounds["shown"].as_u64().unwrap(), shown);
    assert!(found > shown);
}

const FAN_OUT: &str = "kind: app
version: 0.3.1
app:
  name: fan-out
  mode: workflow
workflow:
  graph:
    edges:
    - id: s-a
      source: s
      target: a
    - id: s-b
      source: s
      target: b
    nodes:
    - data:
        title: Begin
        type: start
      id: s
    - data:
        title: Left
        type: end
      id: a
    - data:
        title: Right
        type: end
      id: b
";

#[test]
fn a_consumer_cut_alone_sets_truncated() {
    let fixture = Fixture::empty();
    fixture.write("apps/fan-out.yml", FAN_OUT);
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let full = context(&mut engine, json!({"label": "Begin"}));
    assert_eq!(consumer_labels(&full), ["Left", "Right"], "{}", dump(&full));
    assert_eq!(full["bounds"]["sections"]["dependencies"]["found"], 0);
    assert_eq!(full["bounds"]["sections"]["variables"]["found"], 0);
    assert_eq!(full["bounds"]["truncated"], false);
    let exact = context(&mut engine, json!({"label": "Begin", "max_related": 2}));
    assert_eq!(exact["bounds"]["truncated"], false, "{}", dump(&exact));
    assert_eq!(exact["bounds"]["complete"], true);
    let cut = context(&mut engine, json!({"label": "Begin", "max_related": 1}));
    let consumers = &cut["bounds"]["sections"]["consumers"];
    assert_eq!(consumers["found"], 2, "{}", dump(&cut));
    assert_eq!(consumers["shown"], 1);
    assert_eq!(consumers["truncated"], true);
    assert_eq!(cut["bounds"]["truncated"], true);
    assert_eq!(cut["bounds"]["found"], 2);
    assert_eq!(cut["bounds"]["shown"], 1);
}

#[test]
fn labels_resolve_only_to_dify_subjects() {
    let fixture = Fixture::empty();
    fixture.write(
        "apps/llm-simple.yml",
        include_str!("../fixtures/dify/llm-simple.yml"),
    );
    fixture.write(
        "flows/invoice-reminder.json",
        include_str!("../fixtures/n8n/invoice-reminder.json"),
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let invoice = context(&mut engine, json!({"label": "Send Invoice"}));
    assert_eq!(invoice["state"], "EMPTY", "{}", dump(&invoice));
    let trace = tools::call(&mut engine, "dify_trace", json!({"label": "Send Invoice"})).unwrap();
    assert_eq!(trace["state"], "EMPTY", "{}", dump(&trace));
    let start = context(&mut engine, json!({"label": "Start"}));
    assert_eq!(start["selected"]["kind"], "dify.node", "{}", dump(&start));
    assert_eq!(consumer_labels(&start), ["LLM"]);
}

#[test]
fn raw_node_ids_and_app_names_resolve() {
    let (_fixture, mut engine) = engine();
    let raw = context(&mut engine, json!({"label": "llm_node"}));
    assert_eq!(raw["selected"]["label"], "LLM", "{}", dump(&raw));
    assert_eq!(consumer_labels(&raw), ["End"]);
    let shared = tools::call(&mut engine, "dify_context", json!({"label": "start_node"}));
    assert!(shared.unwrap_err().contains("ambiguous"));
    let variable = context(&mut engine, json!({"label": "conversation:message"}));
    assert_eq!(
        consumer_labels(&variable),
        ["Answer"],
        "{}",
        dump(&variable)
    );
    let app = context(&mut engine, json!({"label": "llm-simple"}));
    assert_eq!(app["selected"]["kind"], "dify.app", "{}", dump(&app));
    let members = app["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["label"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(members, ["Start", "LLM", "End"], "{}", dump(&app));
    assert_eq!(app["bounds"]["sections"]["nodes"]["found"], 3);
}

#[test]
fn fragment_stops_at_the_node_last_line() {
    let (_fixture, mut engine) = engine();
    let llm = node_id(&engine, "LLM", "llm-simple");
    let report = context(&mut engine, json!({"label": llm.as_str()}));
    let fragment = &report["fragments"][0];
    assert_eq!(fragment["start_line"], 30, "{}", dump(&report));
    assert_eq!(fragment["end_line"], 41);
    assert_eq!(fragment["truncated"], false);
    let lines = fragment["lines"].as_array().unwrap();
    assert_eq!(lines.first().unwrap()["text"], "    - data:");
    assert_eq!(lines.last().unwrap()["text"], "      type: custom");
    assert!(!dump(fragment).contains("title: End"), "{}", dump(fragment));
}
