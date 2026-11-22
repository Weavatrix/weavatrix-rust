//! A depth-1 clone ends history at its boundary in every walk, and the
//! analytics say which commits' changes cannot be known.

#![cfg(feature = "git")]

use super::revisions::git;
use crate::support::GitFixture;
use blazingly_json::json;
use std::path::PathBuf;
use weavatrix_rust::{Weavatrix, tools};

struct Clone(PathBuf);

impl Drop for Clone {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn shallow_clone(fixture: &GitFixture) -> Clone {
    let target = fixture.root.with_extension("shallow");
    let source = format!(
        "file:///{}",
        fixture
            .root
            .to_string_lossy()
            .replace('\\', "/")
            .trim_start_matches('/')
    );
    git(
        fixture.root.parent().unwrap(),
        &[
            "clone",
            "-q",
            "--depth",
            "1",
            &source,
            &target.to_string_lossy(),
        ],
    );
    Clone(target)
}

#[test]
fn analytics_and_cross_repo_walks_stop_at_a_shallow_boundary() {
    let fixture = GitFixture::new();
    for round in 1..=3 {
        fixture.write("src/app.js", &format!("export const round = {round};\n"));
        fixture.commit(&format!("round {round}"));
    }
    let clone = shallow_clone(&fixture);
    let head = git(&clone.0, &["rev-parse", "HEAD"]);
    let mut engine = Weavatrix::open(&clone.0).unwrap();

    let plain = tools::call(&mut engine, "git_history", json!({})).unwrap();
    assert_eq!(plain["history_truncated"], true, "{plain}");
    for args in [
        json!({"include_analytics": true}),
        json!({"include_analytics": true, "max_commits": 1}),
        json!({"include_analytics": true, "first_parent": true}),
    ] {
        let report = tools::call(&mut engine, "git_history", args.clone())
            .unwrap_or_else(|error| panic!("{args}: {error}"));
        assert_eq!(report["history_truncated"], true, "{report}");
        let analytics = &report["analytics"];
        assert_eq!(analytics["commits"][0]["id"], json!(head), "{report}");
        assert_eq!(analytics["commits"][0]["parent_missing"], true, "{report}");
        assert_eq!(
            analytics["shallow_boundary"]["commits_without_parent"], 1,
            "{report}"
        );
    }

    let path = clone.0.to_string_lossy().into_owned();
    for action in ["histories", "shared_commits"] {
        let report = tools::call(
            &mut engine,
            "cross_repo_git",
            json!({
                "action": action,
                "max_commits": 1,
                "repositories": [{"path": path, "name": "shallow"}, {"path": path, "name": "again"}]
            }),
        )
        .unwrap_or_else(|error| panic!("{action}: {error}"));
        if action == "histories" {
            let first = &report["repositories"][0];
            assert_eq!(first["commits"], json!([head]), "{report}");
            assert_eq!(first["history_truncated"], true, "{report}");
        } else {
            assert_eq!(report["history_truncated"], true, "{report}");
            assert_eq!(report["commits"][0]["id"], json!(head), "{report}");
        }
    }
}

#[test]
fn a_root_commit_changes_every_file_in_its_tree() {
    let fixture = GitFixture::new();
    fixture.write("src/a.js", "export const a = 1;\n");
    fixture.write("src/b.js", "export const b = 1;\n");
    fixture.commit("root");
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(
        &mut engine,
        "git_history",
        json!({"include_analytics": true}),
    )
    .unwrap();
    assert_eq!(
        report["analytics"]["commits"][0]["changed_files"], 2,
        "{report}"
    );
}
