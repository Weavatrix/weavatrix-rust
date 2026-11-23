//! An argument is declared and applied, or it is an error. An unknown name,
//! a value outside the declared range, or a parameter the tool never read
//! used to come back as a plausible answer.

mod effects;
mod paths;

use crate::language_fixture::Fixture;
use blazingly_json::{Value, json};
use weavatrix_rust::{Weavatrix, tools};

pub(super) fn small_app() -> Fixture {
    let fixture = Fixture::new();
    fixture.write(
        "src/hub.js",
        "import { helper } from './lib/util.js';\nexport function hub() {\n  return helper(1);\n}\n",
    );
    fixture.write(
        "src/lib/util.js",
        "export function helper(value) {\n  const doubled = value * 2;\n  return doubled;\n}\n\nexport const after = 1;\nexport const tail = 2;\n",
    );
    fixture
}

pub(super) fn error(engine: &mut Weavatrix, tool: &str, args: Value) -> String {
    tools::call(engine, tool, args).expect_err(tool)
}

#[test]
fn every_tool_refuses_an_argument_its_schema_does_not_declare() {
    let fixture = small_app();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    for tool in tools::catalog() {
        assert_eq!(
            tool.input_schema["additionalProperties"], false,
            "{} must advertise a closed schema",
            tool.name
        );
        let message = error(&mut engine, tool.name, json!({"not_an_argument": 1}));
        assert!(
            message.contains("unknown argument `not_an_argument`"),
            "{}: {message}",
            tool.name
        );
    }
}

#[test]
fn a_retired_argument_says_it_was_never_applied() {
    let fixture = small_app();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    for (tool, args) in [
        (
            "get_dependents",
            json!({"label": "helper", "include_container_importers": true}),
        ),
        (
            "get_dependents",
            json!({"label": "helper", "timeout_ms": 5}),
        ),
        ("run_audit", json!({"changed_files": ["src/hub.js"]})),
        (
            "query_graph",
            json!({"question": "hub", "augment_seeds": true}),
        ),
        (
            "context_bundle",
            json!({"label": "hub", "max_source_files": 2}),
        ),
        (
            "get_architecture_contract",
            json!({"baseline_mode": "none"}),
        ),
    ] {
        let message = error(&mut engine, tool, args);
        assert!(message.contains("never applied"), "{tool}: {message}");
    }
}

#[test]
fn a_relation_no_edge_carries_is_an_error_naming_the_relations_present() {
    let fixture = small_app();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let message = error(
        &mut engine,
        "get_neighbors",
        json!({"label": "file:src/hub.js", "relation_filter": "nonsense_rel"}),
    );
    assert!(message.contains("nonsense_rel"), "{message}");
    assert!(message.contains("imports"), "{message}");
    let message = error(
        &mut engine,
        "query_graph",
        json!({"seed_files": ["src/hub.js"], "relation_filter": ["imports", "nonsense_rel"]}),
    );
    assert!(message.contains("nonsense_rel"), "{message}");
}

#[test]
fn ranked_lists_refuse_a_zero_top_n_and_say_so_in_the_schema() {
    let fixture = small_app();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    for tool in ["god_nodes", "list_communities", "module_map"] {
        let message = error(&mut engine, tool, json!({"top_n": 0}));
        assert!(
            message.contains("top_n must be at least 1"),
            "{tool}: {message}"
        );
        let schema = tools::catalog()
            .into_iter()
            .find(|definition| definition.name == tool)
            .unwrap()
            .input_schema;
        assert_eq!(schema["properties"]["top_n"]["minimum"], 1, "{tool}");
    }
    for members in [0, 2001] {
        let message = error(&mut engine, "build_graph", json!({"max_members": members}));
        assert!(message.contains("between 1 and 2000"), "{message}");
    }
}

#[test]
fn unknown_walk_values_are_errors() {
    let fixture = small_app();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    for (args, needle) in [
        (json!({"seed_files": ["src/hub.js"], "mode": "xyz"}), "mode"),
        (
            json!({"seed_files": ["src/hub.js"], "flow_direction": "up"}),
            "flow_direction",
        ),
        (
            json!({"seed_files": ["src/hub.js"], "intent": "why"}),
            "intent",
        ),
        (json!({"seed_files": ["src/hub.js"], "depth": "2"}), "depth"),
    ] {
        let message = error(&mut engine, "query_graph", args);
        assert!(message.contains(needle), "{needle}: {message}");
    }
    let message = error(
        &mut engine,
        "get_neighbors",
        json!({"label": "file:src/hub.js", "response_detail": "fulll"}),
    );
    assert!(message.contains("response_detail"), "{message}");
}
