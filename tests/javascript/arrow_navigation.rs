//! Source navigation over arrow functions: definitions, extents, callers and
//! positions inside names and template literals.

use crate::sources::{
    SERVICE, SERVICE_SOURCE, TELEMETRY_SOURCE, UTILS, UTILS_SOURCE, call, controller, locate,
};
use blazingly_json::{Value, json};

fn references(report: &Value) -> Vec<(String, u64, String)> {
    report["references"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            (
                item["role"].as_str().unwrap_or_default().to_owned(),
                item["span"]["start"]["line"].as_u64().unwrap_or_default(),
                item["node"]["label"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            )
        })
        .collect()
}

#[test]
fn exported_arrows_with_destructured_parameters_are_definitions() {
    let (_fixture, mut engine) = controller();
    let (line, _) = locate(
        TELEMETRY_SOURCE,
        "export const formatCapturedFlow",
        "export",
    );
    let report = call(
        &mut engine,
        "go_to_definition",
        json!({"label": "formatCapturedFlow"}),
    );
    assert_eq!(report["state"], "RESOLVED", "{report}");
    assert_eq!(report["definition"]["kind"], "function");
    assert_eq!(report["definition"]["span"]["start"]["line"], line);

    let report = call(
        &mut engine,
        "find_references",
        json!({"label": "getCapturedFlowsPagination"}),
    );
    let (call_line, column) = locate(SERVICE_SOURCE, "const pagination", "getCaptured");
    assert!(
        references(&report).contains(&(
            "reference".to_owned(),
            u64::from(call_line),
            "listFlows".to_owned()
        )),
        "{report}"
    );
    let report = call(
        &mut engine,
        "go_to_definition",
        json!({"path": SERVICE, "line": call_line, "column": column}),
    );
    assert_eq!(report["state"], "RESOLVED", "{report}");
    assert_eq!(report["definition"]["label"], "getCapturedFlowsPagination");
}

#[test]
fn expression_arrows_end_with_their_own_expression() {
    let (_fixture, mut engine) = controller();
    let (start, _) = locate(UTILS_SOURCE, "export const getGroupByTime =", "export");
    let excerpt = call(
        &mut engine,
        "read_source",
        json!({"label": "getGroupByTime", "before": 0, "after": 0}),
    );
    assert_eq!(excerpt["start_line"], start);
    assert_eq!(excerpt["end_line"], start + 1, "{excerpt}");

    let (string_start, _) = locate(UTILS_SOURCE, "const getGroupByTimeString", "const");
    let excerpt = call(
        &mut engine,
        "read_source",
        json!({"label": "getGroupByTimeString", "before": 0, "after": 0}),
    );
    assert_eq!(excerpt["start_line"], string_start);
    assert_eq!(excerpt["end_line"], string_start + 6, "{excerpt}");

    let report = call(
        &mut engine,
        "go_to_definition",
        json!({"label": "getGroupByType"}),
    );
    assert_eq!(report["state"], "RESOLVED", "{report}");
    assert_eq!(report["definition"]["kind"], "function");

    let report = call(
        &mut engine,
        "find_references",
        json!({"label": "getGroupByTime"}),
    );
    let (single_caller, _) = locate(
        UTILS_SOURCE,
        "getGroupByTime(minutes, groupByTimeOptions)",
        "const",
    );
    let (plural_caller, _) = locate(UTILS_SOURCE, "getGroupByTime(minutes)", "const");
    let found = references(&report);
    assert!(
        found.contains(&(
            "reference".to_owned(),
            u64::from(single_caller),
            "getGroupByType".to_owned()
        )),
        "{report}"
    );
    assert!(
        found.contains(&(
            "reference".to_owned(),
            u64::from(plural_caller),
            "getGroupByTypes".to_owned()
        )),
        "{report}"
    );
    assert!(
        found
            .iter()
            .all(|(role, _, caller)| role != "reference" || caller != "getGroupByTime"),
        "getGroupByTime never calls itself: {report}"
    );
}

#[test]
fn a_call_inside_a_template_resolves_to_its_own_name() {
    let (_fixture, mut engine) = controller();
    for name in ["getGroupByTimeString", "getGroupByTimeOptions"] {
        let (line, column) = locate(UTILS_SOURCE, "`time(${", &format!("{name}("));
        let report = call(
            &mut engine,
            "go_to_definition",
            json!({"path": UTILS, "line": line, "column": column}),
        );
        assert_eq!(report["state"], "RESOLVED", "{report}");
        assert_eq!(report["definition"]["label"], name, "{report}");
        assert_eq!(report["occurrence"]["role"], "usage");
        assert_eq!(report["occurrence"]["span"]["start"]["column"], column);
    }
}

#[test]
fn a_column_inside_a_name_resolves_like_its_first_column() {
    let (_fixture, mut engine) = controller();
    let (line, column) = locate(SERVICE_SOURCE, "new AttackTableDataHandler", "AttackTable");
    let width = u32::try_from("AttackTableDataHandler".len()).unwrap();
    for at in [column, column + 1, column + width - 1] {
        let report = call(
            &mut engine,
            "go_to_definition",
            json!({"path": SERVICE, "line": line, "column": at}),
        );
        assert_eq!(report["state"], "RESOLVED", "column {at}: {report}");
        assert_eq!(report["definition"]["label"], "AttackTableDataHandler");
        assert_eq!(
            report["occurrence"]["span"]["end"]["column"],
            column + width
        );
    }

    let (line, column) = locate(UTILS_SOURCE, "getGroupByTime(minutes)", "getGroupByTime(");
    let report = call(
        &mut engine,
        "go_to_definition",
        json!({"path": UTILS, "line": line, "column": column + 3}),
    );
    assert_eq!(report["state"], "RESOLVED", "{report}");
    assert_eq!(report["occurrence"]["role"], "usage", "{report}");
    assert_eq!(report["definition"]["label"], "getGroupByTime");
}
