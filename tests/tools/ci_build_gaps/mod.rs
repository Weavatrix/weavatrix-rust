//! Regressions for the `build_graph`, `ci_restrictions` and `ci_protection`
//! gaps found by the api-build-ci audit.

use crate::language_fixture::Fixture;
use blazingly_json::{Value, json};
use weavatrix_rust::{Weavatrix, tools};

mod build_graph_gaps;
mod protection_gaps;
mod restriction_budget;
mod restriction_gaps;

fn call(fixture: &Fixture, tool: &str, args: Value) -> Value {
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    tools::call(&mut engine, tool, args).unwrap()
}

fn call_err(fixture: &Fixture, tool: &str, args: Value) -> String {
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    tools::call(&mut engine, tool, args).unwrap_err()
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

fn row<'a>(report: &'a Value, id: &str) -> &'a Value {
    report["restrictions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == id)
        .unwrap_or_else(|| panic!("missing restriction {id}: {report}"))
}

fn empty_args() -> Value {
    json!({})
}
