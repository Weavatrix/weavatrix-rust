use super::call;
use crate::language_fixture::Fixture;
use blazingly_json::{Value, json};
use std::fmt::Write;

fn len(report: &Value, pointer: &str) -> u64 {
    report
        .pointer(pointer)
        .and_then(Value::as_array)
        .map_or(0, |items| items.len() as u64)
}

fn total(report: &Value, pointer: &str) -> u64 {
    report.pointer(pointer).and_then(Value::as_u64).unwrap()
}

/// api-build-ci-20: a token budget trims side channels before the
/// restrictions, and every truncation flag tells the truth afterwards.
#[test]
fn token_budget_trims_side_channels_first_and_flags_every_cut() {
    let fixture = Fixture::new();
    fixture.write(
        "Cargo.toml",
        "[package]\nname = 'demo'\nversion = '0.1.0'\n",
    );
    fixture.write("src/lib.rs", "pub fn value() {}\n");
    for workflow in ["a", "b", "c"] {
        let mut steps = String::new();
        for index in 0..6 {
            writeln!(
                steps,
                "      - run: cargo test --test case_{workflow}_{index}"
            )
            .unwrap();
        }
        fixture.write(
            &format!(".github/workflows/{workflow}.yml"),
            &format!(
                "on: push\njobs:\n  checks:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n{steps}"
            ),
        );
    }
    let full = call(&fixture, "ci_restrictions", json!({}));
    let restrictions = total(&full, "/restrictions_total");
    assert_eq!(restrictions, 18, "{full}");
    let mut restrictions_cut = false;
    for budget in (600..=4000).step_by(200) {
        let report = call(&fixture, "ci_restrictions", json!({"token_budget": budget}));
        let kept = len(&report, "/restrictions");
        assert_eq!(total(&report, "/restrictions_total"), restrictions);
        assert_eq!(
            report["truncated"],
            kept < restrictions,
            "{budget}: {report}"
        );
        let workflows = len(&report, "/workflows");
        assert_eq!(total(&report, "/workflows_total"), 3, "{budget}: {report}");
        assert_eq!(report["workflows_truncated"], workflows < 3, "{budget}");
        let unresolved = len(&report, "/unresolved");
        assert_eq!(
            report["unresolved_truncated"],
            unresolved < total(&report, "/unresolved_total"),
            "{budget}: {report}"
        );
        let read = len(&report, "/config_inputs/read");
        assert_eq!(
            report["config_inputs"]["read_truncated"],
            read < total(&report, "/config_inputs/read_total"),
            "{budget}: {report}"
        );
        if kept < restrictions {
            restrictions_cut = true;
            assert_eq!(workflows, 0, "{budget}: workflows outlived restrictions");
            assert_eq!(read, 0, "{budget}: config digests outlived restrictions");
        }
    }
    assert!(
        restrictions_cut,
        "no budget in the range trimmed restrictions"
    );
}
