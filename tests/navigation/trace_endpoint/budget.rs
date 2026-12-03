use super::handlers::trace;
use crate::tool_fixture::Fixture;
use blazingly_json::json;
use std::fmt::Write as _;
use weavatrix_rust::{Weavatrix, tools};

#[test]
fn a_trace_budget_keeps_the_handler_and_connected_call_rows() {
    let definition = tools::catalog()
        .into_iter()
        .find(|tool| tool.name == "trace_endpoint")
        .unwrap();
    assert_eq!(
        definition.input_schema["properties"]["token_budget"]["type"],
        "integer"
    );
    let fixture = Fixture::new();
    let mut source = "import express from 'express';\nconst app = express();\n\
        app.get('/pipeline', run);\nfunction run() { return step0(); }\n"
        .to_owned();
    for index in 0..45 {
        writeln!(
            source,
            "function step{index}() {{ return step{}(); }}",
            index + 1
        )
        .unwrap();
    }
    source.push_str("function step45() { return 1; }\n");
    fixture.write("app.js", &source);
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let full = trace(
        &mut engine,
        json!({"path": "/pipeline", "max_depth": 50, "max_nodes": 50}),
    );
    let compact = trace(
        &mut engine,
        json!({"path": "/pipeline", "max_depth": 50, "max_nodes": 50, "token_budget": 1400}),
    );
    assert_eq!(full["state"], "COMPLETE", "{full}");
    assert_eq!(compact["state"], "INCOMPLETE", "{compact}");
    assert_eq!(compact["handler"], full["handler"], "{compact}");
    assert_eq!(compact["token_budget"]["fit"], true, "{compact}");
    let nodes = compact["nodes"].as_array().unwrap();
    assert!(nodes.iter().any(|row| row["label"] == "step0"), "{compact}");
    let removed = &full["nodes"].as_array().unwrap()[nodes.len()..];
    assert_eq!(compact["omitted_count"], removed.len(), "{compact}");
    for edge in compact["edges"].as_array().unwrap() {
        assert!(
            !removed
                .iter()
                .any(|node| node["id"] == edge["source"] || node["id"] == edge["target"])
        );
    }
    assert!(
        tools::call(
            &mut engine,
            "trace_endpoint",
            json!({"path": "/pipeline", "token_budget": 10})
        )
        .unwrap_err()
        .contains("minimum endpoint")
    );
}
