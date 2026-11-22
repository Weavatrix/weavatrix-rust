//! Parameters that were accepted and ignored now change the answer.

use super::{error, small_app};
use blazingly_json::{Value, json};
use weavatrix_rust::{Weavatrix, tools};

fn labels(report: &Value) -> Vec<String> {
    report["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row["node"]["label"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn query_graph_intent_sets_the_walk_direction_and_is_echoed() {
    let fixture = small_app();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let node = tools::call(&mut engine, "get_node", json!({"label": "helper"})).unwrap();
    let seed = node["node"]["id"].clone();
    let incoming = tools::call(
        &mut engine,
        "query_graph",
        json!({"seed_symbols": [seed.clone()], "intent": "callers", "depth": 1}),
    )
    .unwrap();
    assert_eq!(incoming["intent"], "callers");
    assert!(
        labels(&incoming)
            .iter()
            .any(|label| label == "hub" || label == "src/hub.js"),
        "{incoming}"
    );
    let outgoing = tools::call(
        &mut engine,
        "query_graph",
        json!({"seed_symbols": [seed], "intent": "callees", "depth": 1}),
    )
    .unwrap();
    assert_eq!(outgoing["intent"], "callees");
    assert!(
        !labels(&outgoing).iter().any(|label| label == "hub"),
        "{outgoing}"
    );
    let dfs = tools::call(
        &mut engine,
        "query_graph",
        json!({"seed_files": ["src/hub.js"], "mode": "dfs", "depth": 1}),
    )
    .unwrap();
    assert_eq!(dfs["traversal"], "dfs");
}

#[test]
fn read_source_after_counts_from_the_end_of_a_label_span() {
    let fixture = small_app();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let plain = tools::call(&mut engine, "read_source", json!({"label": "helper"})).unwrap();
    let widened = tools::call(
        &mut engine,
        "read_source",
        json!({"label": "helper", "before": 0, "after": 2}),
    )
    .unwrap();
    assert_eq!(widened["start_line"], 1, "{widened}");
    assert_eq!(
        widened["end_line"], 6,
        "two lines past the span end: {widened}"
    );
    assert_ne!(plain["end_line"], widened["end_line"]);
    let message = error(
        &mut engine,
        "read_source",
        json!({"label": "helper", "path": "src/lib/util.js"}),
    );
    assert!(message.contains("not both"), "{message}");
}

#[cfg(feature = "search")]
#[test]
fn search_code_returns_the_context_lines_it_was_asked_for() {
    let fixture = small_app();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(
        &mut engine,
        "search_code",
        json!({"query": "const doubled", "before": 1, "after": 1}),
    )
    .unwrap();
    let first = &report["matches"][0];
    assert_eq!(first["before"][0]["line"], 1, "{report}");
    assert_eq!(first["after"][0]["line"], 3, "{report}");
    let bare = tools::call(
        &mut engine,
        "search_code",
        json!({"query": "const doubled"}),
    )
    .unwrap();
    assert!(bare["matches"][0].get("before").is_none(), "{bare}");
}

#[cfg(feature = "semantic")]
#[test]
fn semantic_link_min_similarity_filters_query_hits() {
    let fixture = small_app();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    for floor in [json!(0.99), json!(99)] {
        let report = tools::call(
            &mut engine,
            "semantic_link",
            json!({"query": "helper", "min_similarity": floor}),
        )
        .unwrap();
        let hits = report["hits"].as_array().unwrap();
        assert!(
            hits.iter()
                .all(|hit| hit["score"].as_f64().unwrap() >= 0.99),
            "{report}"
        );
        assert_eq!(report["min_similarity"], 0.99);
    }
    let message = error(
        &mut engine,
        "semantic_link",
        json!({"query": "helper", "top_k": 0}),
    );
    assert!(message.contains("top_k"), "{message}");
}

#[test]
fn a_candidate_contract_is_validated_and_previewed() {
    let fixture = small_app();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let invalid = json!({
        "components": [{"id": "lib", "paths": ["src/lib"]}],
        "dependencyRules": [{"id": "r", "action": "forbid", "from": ["lib"], "to": ["lib"], "kinds": ["importz"]}]
    });
    let message = error(
        &mut engine,
        "get_architecture_contract",
        json!({"action": "preview", "candidate_contract": invalid}),
    );
    assert!(message.contains("importz"), "{message}");
    let candidate = json!({
        "components": [{"id": "app", "paths": ["src/hub.js"]}, {"id": "lib", "paths": ["src/lib"]}],
        "dependencyRules": [{"id": "app-not-lib", "action": "forbid", "from": ["app"], "to": ["lib"], "kinds": ["imports"]}]
    });
    let report = tools::call(
        &mut engine,
        "get_architecture_contract",
        json!({"action": "preview", "candidate_contract": candidate}),
    )
    .unwrap();
    assert_eq!(report["state"], "PREVIEW", "{report}");
    assert_eq!(report["verification"]["state"], "BLOCKED", "{report}");
    assert!(report["verification"]["new_total"].as_u64().unwrap() >= 1);
}
