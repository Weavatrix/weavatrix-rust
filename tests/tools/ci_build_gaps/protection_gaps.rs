use super::call;
use crate::language_fixture::Fixture;
use blazingly_json::{Value, json};

fn crate_fixture(command: &str) -> Fixture {
    let fixture = Fixture::new();
    fixture.write(
        "Cargo.toml",
        "[package]\nname = 'demo'\nversion = '0.1.0'\n",
    );
    fixture.write("src/lib.rs", "pub fn value() {}\n");
    fixture.write("src/main.rs", "fn main() {}\n");
    fixture.write("tests/it.rs", "#[test] fn it() {}\n");
    fixture.write("benches/suite.rs", "fn main() {}\n");
    fixture.write(
        ".github/workflows/ci.yml",
        &format!("on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: {command}\n"),
    );
    fixture
}

fn cargo_targets(report: &Value) -> Vec<String> {
    report["candidate_checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["kind"] == "cargo_test")
        .unwrap_or_else(|| panic!("no cargo_test candidate: {report}"))["selected_targets"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// api-build-ci-22: a worktree file the graph does not hold is UNMATCHED and
/// binds to no member, a path that is missing, empty or outside the root is
/// an error, and a backslash spelling binds like the forward-slash one.
#[test]
fn unmatched_and_escaping_paths_are_not_bound_to_the_root_member() {
    let fixture = crate_fixture("cargo test");
    fixture.write("assets/blob.bin", "\u{0}\u{1}");
    for bad in ["no/such/file.rs", "../outside.rs", ""] {
        let error = super::call_err(&fixture, "ci_protection", json!({"files": [bad]}));
        assert!(!error.is_empty(), "{bad:?}");
    }
    let report = call(
        &fixture,
        "ci_protection",
        json!({"files": ["assets/blob.bin", "src\\lib.rs"]}),
    );
    let changed = report["changed"].as_array().unwrap();
    assert_eq!(report["changed_total"], 2);
    assert_eq!(report["unmatched_total"], 1, "{report}");
    let row = &changed[0];
    assert_eq!(
        row["build_membership"]["resolution"], "UNMATCHED",
        "{report}"
    );
    assert!(
        row["build_membership"]["member_ids"]
            .as_array()
            .unwrap()
            .is_empty(),
        "{report}"
    );
    assert_eq!(row["in_graph"], false, "{report}");
    assert_eq!(changed[1]["file"], "src/lib.rs", "{report}");
    assert_eq!(changed[1]["in_graph"], true, "{report}");
    assert_ne!(changed[1]["build_membership"]["resolution"], "UNMATCHED");

    let none = call(
        &fixture,
        "ci_protection",
        json!({"files": ["assets/blob.bin"]}),
    );
    assert!(
        none["candidate_checks"]
            .as_array()
            .unwrap()
            .iter()
            .all(
                |item| item["selected_members"].as_array().unwrap().is_empty()
                    && item["relation"] != "TARGET_CHECK_CANDIDATE"
            ),
        "{none}"
    );
    assert_eq!(none["status"], "INCOMPLETE", "{none}");
}

/// api-build-ci-23: `cargo test --all-targets` covers the lib, bin and bench
/// targets, and plain `cargo test` covers the lib and bin unit tests.
#[test]
fn cargo_test_selection_follows_its_target_flags() {
    let all = crate_fixture("cargo test --locked --all-targets --all-features");
    let report = call(
        &all,
        "ci_protection",
        json!({"files": ["src/lib.rs", "benches/suite.rs"]}),
    );
    let targets = cargo_targets(&report);
    for expected in ["lib:demo", "bin:demo", "bench:suite", "test:it"] {
        assert!(targets.contains(&expected.to_owned()), "{targets:?}");
    }

    let plain = crate_fixture("cargo test");
    let targets = cargo_targets(&call(
        &plain,
        "ci_protection",
        json!({"files": ["src/lib.rs"]}),
    ));
    assert!(targets.contains(&"lib:demo".to_owned()), "{targets:?}");
    assert!(!targets.contains(&"bench:suite".to_owned()), "{targets:?}");

    let named = crate_fixture("cargo test --test it");
    let targets = cargo_targets(&call(
        &named,
        "ci_protection",
        json!({"files": ["src/lib.rs"]}),
    ));
    assert_eq!(targets, vec!["test:it".to_owned()]);
}
