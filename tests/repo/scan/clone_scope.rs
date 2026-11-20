#![cfg(feature = "clone")]
//! `find_duplicates` reads the files the graph reads: a nested `build/`
//! module is compared, and a copy inside an agent worktree is dropped and
//! counted rather than silently missing.

use crate::support::GitFixture;
use blazingly_json::{Value, json};
use weavatrix_rust::{Weavatrix, tools};

const BODY: &str = "export function total(items) {\n  let sum = 0\n  for (const item of items) {\n    if (item > 10) {\n      sum += item * 2\n    } else {\n      sum += item + 1\n    }\n  }\n  return sum\n}\n";

fn pair_paths(report: &Value) -> Vec<(String, String)> {
    let mut pairs = report["pairs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pair| {
            let mut sides = [
                pair["left"]["path"].as_str().unwrap().to_owned(),
                pair["right"]["path"].as_str().unwrap().to_owned(),
            ];
            sides.sort();
            (sides[0].clone(), sides[1].clone())
        })
        .collect::<Vec<_>>();
    pairs.sort();
    pairs.dedup();
    pairs
}

#[test]
fn a_nested_build_module_is_compared_and_worktree_copies_are_counted() {
    let fixture = GitFixture::new();
    fixture.write("src/a.js", BODY);
    fixture.write("src/build/b.js", BODY);
    fixture.write("src/c/d.js", BODY);
    fixture.write(".worktrees/copy/src/a.js", BODY);
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(
        &mut engine,
        "find_duplicates",
        // A JavaScript `build/` path is classified output, so opt in to see it.
        json!({"min_tokens": 20, "top_n": 50, "include_classified": true}),
    )
    .unwrap();
    let pairs = pair_paths(&report);
    for expected in [
        ("src/a.js", "src/build/b.js"),
        ("src/build/b.js", "src/c/d.js"),
    ] {
        assert!(
            pairs.contains(&(expected.0.to_owned(), expected.1.to_owned())),
            "{expected:?} missing: {report}"
        );
    }
    assert!(
        pairs.iter().all(
            |(left, right)| !left.starts_with(".worktrees") && !right.starts_with(".worktrees")
        ),
        "{report}"
    );
    assert_eq!(report["statistics"]["nested_output_files"], 1, "{report}");
    assert!(
        report["suppressed"]["policy_excluded_pairs"]
            .as_u64()
            .is_some_and(|count| count > 0),
        "{report}"
    );
}
