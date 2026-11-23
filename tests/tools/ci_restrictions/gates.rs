//! Regressions from the fin-ci rating: the `continue-on-error` default,
//! the doc and packaging gates, and run-step coverage. The fixture
//! workflows are copies of weavatrix-rust's own `ci.yml` and
//! `publish-crate.yml`.

use crate::language_fixture::Fixture;
use blazingly_json::{Value, json};
use weavatrix_rust::{Weavatrix, tools};

const CI: &str = include_str!("../../fixtures/github_ci/ci.yml");
const PUBLISH: &str = include_str!("../../fixtures/github_ci/publish-crate.yml");
pub(super) const CI_PATH: &str = ".github/workflows/ci.yml";
pub(super) const PUBLISH_PATH: &str = ".github/workflows/publish-crate.yml";

pub(super) fn weavatrix_workflows() -> Fixture {
    let fixture = Fixture::new();
    fixture.write(
        "Cargo.toml",
        "[package]\nname = 'demo'\nversion = '0.1.0'\n",
    );
    fixture.write("src/lib.rs", "pub fn value() {}\n");
    fixture.write(CI_PATH, CI);
    fixture.write(PUBLISH_PATH, PUBLISH);
    fixture
}

pub(super) fn call(fixture: &Fixture, args: Value) -> Result<Value, String> {
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    tools::call(&mut engine, "ci_restrictions", args)
}

pub(super) fn row<'a>(report: &'a Value, id: &str) -> &'a Value {
    report["restrictions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == id)
        .unwrap_or_else(|| panic!("missing restriction {id}: {report}"))
}

pub(super) fn rows_of<'a>(report: &'a Value, path: &str) -> Vec<&'a Value> {
    let rows = report["restrictions"].as_array().unwrap().iter();
    rows.filter(|item| item["source"]["path"] == path).collect()
}

#[test]
fn continue_on_error_is_false_unless_declared() {
    let fixture = Fixture::new();
    fixture.write("src/lib.rs", "pub fn value() {}\n");
    fixture.write(
        ".github/workflows/ci.yml",
        "on: push\njobs:\n  steps:\n    runs-on: ubuntu-latest\n    steps:\n      - run: cargo test\n      - run: cargo test\n        continue-on-error: true\n      - run: cargo test\n        continue-on-error: false\n      - run: cargo test\n        continue-on-error: ${{ matrix.experimental }}\n  soft:\n    runs-on: ubuntu-latest\n    continue-on-error: true\n    steps:\n      - run: cargo test\n",
    );
    let report = call(&fixture, json!({})).unwrap();
    let job = &report["workflows"][0]["jobs"][0];
    assert_eq!(job["continue_on_error"], "FALSE", "{report}");
    let classes = job["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| step["continue_on_error"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(classes, ["FALSE", "TRUE", "FALSE", "EXPRESSION"]);
    let effects = (1..=4)
        .map(|index| {
            let id = format!(".github/workflows/ci.yml/steps/{index}/cargo_test/1");
            row(&report, &id)["failure_effect"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect::<Vec<_>>();
    assert_eq!(
        effects,
        [
            "PROPAGATES_IN_JOB",
            "SOFTENED",
            "PROPAGATES_IN_JOB",
            "UNDETERMINED"
        ]
    );
    assert_eq!(
        report["workflows"][0]["jobs"][1]["continue_on_error"],
        "TRUE"
    );
    let soft = row(&report, ".github/workflows/ci.yml/soft/1/cargo_test/1");
    assert_eq!(soft["failure_effect"], "SOFTENED");
    // The weavatrix-rust workflows declare no continue-on-error at all.
    let real = call(&weavatrix_workflows(), json!({})).unwrap();
    let mut seen = 0;
    for job in real["workflows"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|workflow| workflow["jobs"].as_array().unwrap().iter())
    {
        assert_eq!(job["continue_on_error"], "FALSE", "{job}");
        for step in job["steps"].as_array().unwrap() {
            assert_eq!(step["continue_on_error"], "FALSE", "{step}");
            seen += 1;
        }
    }
    assert_eq!(seen, 36, "{real}");
}

#[test]
fn doc_package_and_dry_run_publish_are_restrictions() {
    let report = call(&weavatrix_workflows(), json!({})).unwrap();
    let doc = row(
        &report,
        &format!("{CI_PATH}/docs-and-package/3/cargo_doc/1"),
    );
    assert_eq!(doc["detail"], "warnings denied (RUSTDOCFLAGS -D warnings)");
    assert_eq!(doc["recognition"], "LITERAL_COMMAND");
    assert_eq!(doc["failure_effect"], "PROPAGATES_IN_JOB");
    assert!(doc["source"]["byte_span"]["start"].as_u64().is_some());
    let package = row(
        &report,
        &format!("{CI_PATH}/docs-and-package/4/cargo_package/1"),
    );
    assert!(
        package["detail"]
            .as_str()
            .unwrap()
            .contains("file list only")
    );
    let inline = row(&report, &format!("{PUBLISH_PATH}/verify/4/cargo_doc/1"));
    assert_eq!(
        inline["detail"],
        "warnings denied (RUSTDOCFLAGS -D warnings)"
    );
    let dry_run = row(
        &report,
        &format!("{PUBLISH_PATH}/verify/5/cargo_publish_dry_run/1"),
    );
    assert!(
        dry_run["detail"]
            .as_str()
            .unwrap()
            .contains("nothing uploaded")
    );
    // A real publish is not a check, but it is not dropped either.
    assert!(strings(&report["unresolved"]).iter().any(|item| {
        item.starts_with(&format!(
            "{PUBLISH_PATH}/publish/6: run command not recognised"
        ))
    }));
    let fixture = Fixture::new();
    fixture.write("src/lib.rs", "pub fn value() {}\n");
    fixture.write(
        ".github/workflows/docs.yml",
        "on: push\nenv:\n  RUSTDOCFLAGS: --cfg docsrs\njobs:\n  plain:\n    runs-on: ubuntu-latest\n    steps:\n      - run: cargo doc --no-deps\n  denied:\n    runs-on: ubuntu-latest\n    env:\n      RUSTDOCFLAGS: -D warnings\n    steps:\n      - run: cargo doc --no-deps\n      - run: cargo publish --dry-run --no-verify\n",
    );
    let report = call(&fixture, json!({})).unwrap();
    let plain = row(&report, ".github/workflows/docs.yml/plain/1/cargo_doc/1");
    assert!(
        plain["detail"]
            .as_str()
            .unwrap()
            .contains("without -D warnings")
    );
    let denied = row(&report, ".github/workflows/docs.yml/denied/1/cargo_doc/1");
    assert_eq!(
        denied["detail"],
        "warnings denied (RUSTDOCFLAGS -D warnings)"
    );
    let unverified = row(
        &report,
        ".github/workflows/docs.yml/denied/2/cargo_publish_dry_run/1",
    );
    assert!(
        unverified["detail"]
            .as_str()
            .unwrap()
            .contains("without a verification")
    );
}

#[test]
fn every_run_step_is_a_restriction_or_an_unknown() {
    let report = call(&weavatrix_workflows(), json!({})).unwrap();
    let ids = report["restrictions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    let unresolved = strings(&report["unresolved"]);
    let mut run_steps = 0;
    for workflow in report["workflows"].as_array().unwrap() {
        for job in workflow["jobs"].as_array().unwrap() {
            for step in job["steps"].as_array().unwrap() {
                if step["has_run"].as_bool() != Some(true) {
                    continue;
                }
                run_steps += 1;
                let id = format!(
                    "{}/{}/{}",
                    workflow["path"].as_str().unwrap(),
                    job["id"].as_str().unwrap(),
                    step["index"]
                );
                assert!(
                    ids.iter().any(|item| item.starts_with(&format!("{id}/")))
                        || unresolved
                            .iter()
                            .any(|item| item.starts_with(&format!("{id}: "))),
                    "run step {id} is in neither restrictions nor unresolved: {report}"
                );
            }
        }
    }
    assert_eq!(run_steps, 20, "{report}");
}

fn strings(value: &Value) -> Vec<String> {
    let items = value.as_array().into_iter().flatten();
    items.filter_map(Value::as_str).map(str::to_owned).collect()
}
