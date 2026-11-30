//! `n8n_context` consumers, bounds, row identity and label resolution.

mod fixtures;
mod fragment_bounds;
mod fragments;

use crate::n8n_support::{dump, engine};
use blazingly_json::{Value, json};
use std::collections::BTreeSet;
use weavatrix_rust::{Weavatrix, tools};

const LOAD: &str = "symbol:workflows/invoice-reminder.json#n8n.node:Load_Customer@15:15";

fn context(engine: &mut Weavatrix, args: Value) -> Value {
    tools::call(engine, "n8n_context", args).unwrap()
}

fn consumer_labels(context: &Value) -> BTreeSet<String> {
    context["consumers"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row["label"].as_str().map(str::to_owned))
        .collect()
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

fn line(row: &Value) -> u64 {
    row["span"]["start"]["line"].as_u64().unwrap()
}

#[test]
fn consumers_do_not_depend_on_task_wording() {
    let (_fixture, mut engine) = engine();
    let expected = set(&["Check Customer", "Format Email", "Send Invoice"]);
    for task in [
        None,
        Some("what breaks if I edit the URL"),
        Some("update the url"),
        Some("impact"),
    ] {
        let mut args = json!({"label": LOAD});
        if let (Some(task), Some(object)) = (task, args.as_object_mut()) {
            object.insert("task".to_owned(), json!(task));
        }
        let answer = context(&mut engine, args);
        assert_eq!(
            consumer_labels(&answer),
            expected,
            "{task:?}: {}",
            dump(&answer)
        );
        assert_eq!(answer["bounds"]["complete"], true, "{}", dump(&answer));
    }
    let send = context(
        &mut engine,
        json!({"label": "Send Invoice", "task": "add a column"}),
    );
    assert_eq!(
        consumer_labels(&send),
        set(&["Format Email"]),
        "{}",
        dump(&send)
    );
}

#[test]
fn execute_workflow_callers_are_consumers() {
    let (_fixture, mut engine) = engine();
    let trigger = context(
        &mut engine,
        json!({"label": "When Called", "task": "impact"}),
    );
    assert_eq!(
        consumer_labels(&trigger),
        set(&["Call Load", "Fetch Record"]),
        "{}",
        dump(&trigger)
    );
    let call = trigger["consumers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["label"] == "Call Load")
        .unwrap();
    assert_eq!(call["relation"], "calls_workflow");
    assert_eq!(call["span"]["file"], "workflows/invoice-reminder.json");
    assert_eq!(line(call), 63);
    let workflow = context(&mut engine, json!({"label": "Load Customer Workflow"}));
    assert_eq!(
        consumer_labels(&workflow),
        set(&["Call Load"]),
        "{}",
        dump(&workflow)
    );
    let uncalled = context(&mut engine, json!({"label": "Invoice Reminder"}));
    assert_eq!(consumer_labels(&uncalled), BTreeSet::new());
}

#[test]
fn resource_locator_caller_reaches_the_trigger_of_another_export() {
    let (_fixture, mut engine) = fixtures::realrepo();
    let trigger = context(
        &mut engine,
        json!({"label": "When Executed", "task": "impact"}),
    );
    assert_eq!(
        consumer_labels(&trigger),
        set(&["CRM Call", "Enrich"]),
        "{}",
        dump(&trigger)
    );
    let enrich = trigger["consumers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["label"] == "Enrich")
        .unwrap();
    assert_eq!(enrich["span"]["file"], "workflows/order-sync.json");
    let workflow = context(&mut engine, json!({"label": "Enrich Customer"}));
    assert_eq!(
        consumer_labels(&workflow),
        set(&["Enrich"]),
        "{}",
        dump(&workflow)
    );
}

#[test]
fn exactly_max_related_consumers_is_not_a_cut() {
    let (_fixture, mut engine) = engine();
    let exact = context(&mut engine, json!({"label": LOAD, "max_related": 4}));
    assert_eq!(
        exact["consumers"].as_array().unwrap().len(),
        4,
        "{}",
        dump(&exact)
    );
    assert_eq!(exact["bounds"]["truncated"], false, "{}", dump(&exact));
    assert_eq!(exact["bounds"]["complete"], true);
    assert_eq!(exact["bounds"]["found"], exact["bounds"]["shown"]);
    let cut = context(&mut engine, json!({"label": LOAD, "max_related": 3}));
    assert_eq!(cut["consumers"].as_array().unwrap().len(), 3);
    assert_eq!(cut["bounds"]["truncated"], true);
    assert_eq!(cut["bounds"]["complete"], false);
    assert_eq!(cut["bounds"]["reasons"], json!(["max_related"]));
    assert!(
        cut["bounds"]["found"].as_u64().unwrap() > cut["bounds"]["shown"].as_u64().unwrap(),
        "{}",
        dump(&cut["bounds"])
    );
}

#[test]
fn rows_are_unique_per_relation_target_and_span() {
    let (_fixture, mut engine) = engine();
    let send = context(&mut engine, json!({"label": "Send Invoice"}));
    for section in ["dependencies", "expressions", "consumers"] {
        let rows = send[section].as_array().unwrap();
        let keys = rows
            .iter()
            .map(|row| dump(&json!([row["relation"], row["id"], row["span"]])))
            .collect::<BTreeSet<_>>();
        assert_eq!(keys.len(), rows.len(), "{section}: {}", dump(&send));
    }
    let email = send["dependencies"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["name"] == "Load Customer.email")
        .map(line)
        .collect::<Vec<_>>();
    assert_eq!(email, vec![38, 40], "{}", dump(&send));
    let load = context(&mut engine, json!({"label": LOAD}));
    let sends = load["consumers"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["label"] == "Send Invoice")
        .map(|row| (line(row), row["detail"].as_str().unwrap_or("").to_owned()))
        .collect::<Vec<_>>();
    assert_eq!(
        sends,
        vec![(38, "linked-item".to_owned()), (39, "first".to_owned())],
        "{}",
        dump(&load)
    );
    let note = context(&mut engine, json!({"label": "First Note"}));
    let columns = note["dependencies"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["relation"] == "reads_field")
        .map(|row| row["span"]["start"]["column"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        columns,
        vec![27, 72],
        "two reads on one line: {}",
        dump(&note)
    );
}

#[test]
fn labels_resolve_among_n8n_nodes_only() {
    let (_fixture, mut engine) = fixtures::with_dify(false);
    let empty = context(
        &mut engine,
        json!({"label": "Format Item", "task": "impact"}),
    );
    assert_eq!(empty["state"], "EMPTY", "{}", dump(&empty));
    let dify = engine
        .state()
        .graph()
        .nodes()
        .iter()
        .find(|node| node.label == "Format Item")
        .map(|node| node.id.as_str().to_owned())
        .unwrap();
    let by_id = context(&mut engine, json!({"label": dify}));
    assert_eq!(by_id["state"], "EMPTY", "{}", dump(&by_id));
    assert!(
        by_id["reason"]
            .as_str()
            .unwrap()
            .contains("not an n8n node")
    );
    let (_fixture, mut engine) = fixtures::with_dify(true);
    let n8n = context(&mut engine, json!({"label": "Format Item"}));
    assert_eq!(n8n["selected"]["kind"], "n8n.node", "{}", dump(&n8n));
    assert_eq!(n8n["selected"]["span"]["file"], "workflows/format.json");
}
