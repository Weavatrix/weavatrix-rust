//! Regressions from the fin-ci rating: tag and branch push filters, and
//! the noise of empty `target_kinds` and uncited config digests.

use super::gates::{CI_PATH, PUBLISH_PATH, call, row, rows_of, weavatrix_workflows};
use crate::language_fixture::Fixture;
use blazingly_json::{Value, json};

#[test]
fn tag_filters_decide_push_applicability() {
    let fixture = weavatrix_workflows();
    let scoped = |scenario: Value| {
        let args = json!({"scope": "publish-crate.yml", "scenario": scenario});
        call(&fixture, args).unwrap()
    };
    for branch in ["feature/x", "main", "refs/heads/main"] {
        let report = scoped(json!({"event": "push", "branch": branch}));
        assert_eq!(
            applicability_of(&report, PUBLISH_PATH),
            ["NOT_TRIGGERED"],
            "{branch}: {report}"
        );
    }
    // The tag matches v*; the verify job's `if:` is still a run-time expression.
    for scenario in [
        json!({"event": "push", "tag": "v1.2.3"}),
        json!({"event": "push", "tag": "refs/tags/v1.2.3"}),
        json!({"event": "push", "branch": "refs/tags/v1.2.3"}),
    ] {
        let report = scoped(scenario.clone());
        assert_eq!(
            applicability_of(&report, PUBLISH_PATH),
            ["UNDETERMINED"],
            "{scenario}: {report}"
        );
    }
    let report = scoped(json!({"event": "push", "tag": "nightly"}));
    assert_eq!(
        applicability_of(&report, PUBLISH_PATH),
        ["NOT_TRIGGERED"],
        "{report}"
    );
    // ci.yml filters branches only, so a tag push does not run it.
    let report = call(
        &fixture,
        json!({"scope": "ci.yml", "scenario": {"event": "push", "tag": "v1.2.3"}}),
    );
    let report = report.unwrap();
    assert_eq!(
        applicability_of(&report, CI_PATH),
        ["NOT_TRIGGERED"],
        "{report}"
    );
    for (scenario, message) in [
        (json!({"event": "pull_request", "tag": "v1"}), "event push"),
        (json!({"tag": "v1"}), "event push"),
        (
            json!({"event": "push", "branch": "main", "tag": "v1"}),
            "one ref",
        ),
        (json!({"event": "push", "tag": ""}), "must not be empty"),
    ] {
        let error = call(&fixture, json!({"scenario": scenario})).unwrap_err();
        assert!(error.contains(message), "{scenario}: {error}");
    }
}

#[test]
fn branch_and_tag_filters_either_trigger_and_tags_skip_path_filters() {
    let fixture = Fixture::new();
    fixture.write("src/lib.rs", "pub fn value() {}\n");
    fixture.write(
        ".github/workflows/both.yml",
        "on:\n  push:\n    branches: [main, 'releases/**']\n    tags: ['v*', '!v0*']\n    paths: ['src/**']\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: cargo test\n",
    );
    let id = ".github/workflows/both.yml/test/1/cargo_test/1";
    for (scenario, expected) in [
        (
            json!({"event": "push", "branch": "main", "changed_files": ["src/a.rs"]}),
            "APPLIES_LOCALLY",
        ),
        (
            json!({"event": "push", "branch": "releases/1/x", "changed_files": ["src/a.rs"]}),
            "APPLIES_LOCALLY",
        ),
        (
            json!({"event": "push", "branch": "main", "changed_files": ["docs/a.md"]}),
            "NOT_TRIGGERED",
        ),
        (
            json!({"event": "push", "branch": "dev", "changed_files": ["src/a.rs"]}),
            "NOT_TRIGGERED",
        ),
        (
            json!({"event": "push", "tag": "v1.0", "changed_files": ["docs/a.md"]}),
            "APPLIES_LOCALLY",
        ),
        (json!({"event": "push", "tag": "v0.9"}), "NOT_TRIGGERED"),
        (json!({"event": "push"}), "UNDETERMINED"),
    ] {
        let report = call(&fixture, json!({"scenario": scenario.clone()})).unwrap();
        assert_eq!(
            row(&report, id)["applicability"],
            expected,
            "{scenario}: {report}"
        );
    }
}

#[test]
fn empty_target_kinds_are_omitted_and_config_inputs_cite_the_answer() {
    let fixture = weavatrix_workflows();
    fixture.write("scripts/unrelated.mjs", "export const unrelated = 1;\n");
    let report = call(&fixture, json!({})).unwrap();
    let rows = report["restrictions"].as_array().unwrap();
    for item in rows {
        // A named `--test` is carried in `target`; only unnamed selections
        // list kinds.
        let kinds = item.get("target_kinds");
        if item["kind"] == "cargo_test" && item["target"].is_null() {
            assert!(!kinds.unwrap().as_array().unwrap().is_empty(), "{item}");
        } else {
            assert!(kinds.is_none(), "{item}");
        }
    }
    let inputs = &report["config_inputs"];
    let read = strings_at(inputs, "path");
    assert_eq!(read, [CI_PATH, PUBLISH_PATH], "{inputs}");
    assert_eq!(inputs["read_total"], 2);
    assert_eq!(inputs["read_scope"], "CITED_BY_ANSWER");
    assert_eq!(inputs["inventory_total"], 4, "{inputs}");
    assert!(
        inputs["read"][0]["content_digest"]
            .as_str()
            .unwrap()
            .starts_with("sha3-256:")
    );
    let missing = call(&fixture, json!({"scope": "no-such-workflow"})).unwrap();
    assert_eq!(missing["status"], "NOT_FOUND");
    assert_eq!(missing["config_inputs"]["read"], json!([]));
    assert_eq!(missing["config_inputs"]["inventory_total"], 4);
    let scoped = call(&fixture, json!({"scope": "ci.yml"})).unwrap();
    assert_eq!(strings_at(&scoped["config_inputs"], "path"), [CI_PATH]);
}

/// The distinct applicability values of one workflow's rows, which must
/// exist.
fn applicability_of(report: &Value, path: &str) -> Vec<String> {
    let rows = rows_of(report, path);
    assert!(!rows.is_empty(), "no rows for {path}: {report}");
    let mut values = rows
        .iter()
        .map(|item| item["applicability"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    values.dedup();
    values
}

fn strings_at(inputs: &Value, key: &str) -> Vec<String> {
    let items = inputs["read"].as_array().into_iter().flatten();
    items
        .filter_map(|item| item[key].as_str().map(str::to_owned))
        .collect()
}
