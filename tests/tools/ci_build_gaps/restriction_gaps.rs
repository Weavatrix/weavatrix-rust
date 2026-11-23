use super::{call, call_err, empty_args, row, strings};
use crate::language_fixture::Fixture;
use blazingly_json::json;

const CI: &str = "name: CI
on:
  push:
    branches: [main]
    paths:
      - 'src/**'
      - 'server.js'
jobs:
  lint:
    runs-on: ubuntu-latest
    steps:
      - run: npm run lint
  test:
    runs-on: ubuntu-latest
    steps:
      - run: npm run check
  dynamic:
    runs-on: ubuntu-latest
    steps:
      - run: ${{ matrix.cmd }}
      - run: |
          if [ -f Makefile ]; then make test; fi
";

fn backend() -> Fixture {
    let fixture = Fixture::new();
    fixture.write(
        "package.json",
        r#"{"name":"backend","scripts":{"lint":"eslint .","test":"node --test","check":"npm run lint && npm run test"}}"#,
    );
    fixture.write("server.js", "export const app = 1;\n");
    fixture.write(".github/workflows/ci.yml", CI);
    fixture
}

/// api-build-ci-18: dynamic commands and shell control flow stay unknowns,
/// and every script of an `&&` chain is followed.
#[test]
fn dynamic_commands_and_control_flow_are_explicit_unknowns() {
    let fixture = backend();
    let report = call(&fixture, "ci_restrictions", empty_args());
    let unresolved = strings(&report["unresolved"]);
    assert!(
        unresolved
            .iter()
            .any(|item| item.starts_with(".github/workflows/ci.yml/dynamic/1: dynamic command")),
        "{unresolved:?}"
    );
    assert!(
        unresolved
            .iter()
            .any(|item| item.starts_with(".github/workflows/ci.yml/dynamic/2: shell control flow")),
        "{unresolved:?}"
    );
    assert_eq!(report["status"], "INCOMPLETE");
    let lint = row(&report, ".github/workflows/ci.yml/test/1/npm/npm_script/1");
    assert_eq!(lint["target"], "lint", "{report}");
    let test = row(&report, ".github/workflows/ci.yml/test/1/npm/npm_script/2");
    assert_eq!(test["target"], "test", "{report}");
}

/// api-build-ci-19: changed paths are normalised and the event and branch
/// spellings are checked, so a matching file is never `NOT_TRIGGERED`.
#[test]
fn scenario_paths_events_and_branches_are_normalised() {
    let fixture = backend();
    let lint = ".github/workflows/ci.yml/lint/1/npm_script/1";
    for scenario in [
        json!({"event": "push", "branch": "main", "changed_files": ["src\\a.js"]}),
        json!({"event": "push", "branch": "main", "changed_files": ["./server.js"]}),
        json!({"event": "PUSH", "branch": "main", "changed_files": ["src/a.js"]}),
        json!({"event": "push", "branch": "refs/heads/main", "changed_files": ["src/a.js"]}),
    ] {
        let report = call(&fixture, "ci_restrictions", json!({"scenario": scenario}));
        assert_eq!(
            row(&report, lint)["applicability"],
            "APPLIES_LOCALLY",
            "{scenario}: {report}"
        );
    }
    for scenario in [
        json!({"event": "pushed"}),
        json!({"event": "push", "changed_files": ["../outside.js"]}),
        json!({"event": "push", "changed_files": ["/etc/passwd"]}),
        json!({"event": "push", "changed_files": [""]}),
    ] {
        let error = call_err(&fixture, "ci_restrictions", json!({"scenario": scenario}));
        assert!(error.contains("scenario"), "{scenario}: {error}");
    }
    let skipped = call(
        &fixture,
        "ci_restrictions",
        json!({"scenario": {"event": "push", "branch": "main", "changed_files": ["docs/a.md"]}}),
    );
    let nested = row(&skipped, ".github/workflows/ci.yml/test/1/npm/npm_script/1");
    assert_eq!(nested["applicability"], "NOT_TRIGGERED", "{skipped}");
}

/// api-build-ci-21: a scope that selects no workflow says so.
#[test]
fn a_scope_that_matches_no_workflow_is_not_found() {
    let fixture = backend();
    let report = call(
        &fixture,
        "ci_restrictions",
        json!({"scope": "no-such-workflow"}),
    );
    assert_eq!(report["status"], "NOT_FOUND", "{report}");
    assert_eq!(report["scope_matched"], 0);
    assert!(
        strings(&report["scope_available"]).contains(&".github/workflows/ci.yml".to_owned()),
        "{report}"
    );
    let scoped = call(&fixture, "ci_restrictions", json!({"scope": "ci.yml"}));
    assert_eq!(scoped["scope_matched"], 1, "{scoped}");
    assert_ne!(scoped["status"], "NOT_FOUND");
}
