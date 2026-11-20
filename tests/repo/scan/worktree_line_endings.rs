#![cfg(feature = "git")]
//! Worktree changes are what `git diff <base>` reports: a CRLF checkout of an
//! LF blob is no change under `core.autocrlf` or a `text` attribute, a real
//! edit still is, a file the scan excludes is not a phantom removal, and an
//! edited tracked file the scan no longer reads is still a change.

use crate::support::GitFixture;
use blazingly_json::{Value, json};
use std::path::Path;
use std::process::Command;
use weavatrix_rust::{Weavatrix, tools};

const APP: &str = "export function add(a, b) {\n  return a + b\n}\n";
const USE: &str = "import { add } from './app.js'\nexport function total(items) {\n  return items.reduce((sum, item) => add(sum, item), 0)\n}\n";

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn crlf(fixture: &GitFixture, relative: &str) {
    let path = fixture.root.join(relative);
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(path, text.replace("\r\n", "\n").replace('\n', "\r\n")).unwrap();
}

/// LF blobs committed, then a CRLF checkout whose index stat matches it.
fn crlf_checkout(attributes: Option<&str>) -> GitFixture {
    let fixture = GitFixture::new();
    git(&fixture.root, &["config", "core.autocrlf", "false"]);
    fixture.write("src/app.js", APP);
    fixture.write("src/use.js", USE);
    if let Some(attributes) = attributes {
        fixture.write(".gitattributes", attributes);
        fixture.write("src/legacy.js", "export const legacy = 1\n");
    }
    fixture.commit("lf blobs");
    if attributes.is_none() {
        git(&fixture.root, &["config", "core.autocrlf", "true"]);
    }
    for file in ["src/app.js", "src/use.js", "src/legacy.js"] {
        if fixture.root.join(file).exists() {
            crlf(&fixture, file);
        }
    }
    git(
        &fixture.root,
        &["add", "-u", "--", "src/app.js", "src/use.js"],
    );
    // Agent worktree copies are neither committed nor ignored.
    fixture.write(".worktrees/copy/src/app.js", APP);
    fixture.write(".claude/worktrees/agent/src/app.js", APP);
    fixture
}

fn changed(engine: &mut Weavatrix, args: Value) -> Vec<String> {
    let report = tools::call(engine, "change_impact", args).unwrap();
    report["changed_files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|path| path.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_crlf_checkout_under_autocrlf_is_no_change_and_an_edit_still_is() {
    let fixture = crlf_checkout(None);
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    assert_eq!(changed(&mut engine, json!({})), Vec::<String>::new());
    let diff = tools::call(&mut engine, "graph_diff", json!({"base_ref": "HEAD"})).unwrap();
    assert_eq!(
        diff["counts"],
        json!({"edges_added": 0, "edges_removed": 0, "nodes_added": 0, "nodes_changed": 0, "nodes_removed": 0}),
        "{diff}"
    );

    let edited = std::fs::read_to_string(fixture.root.join("src/use.js"))
        .unwrap()
        .replace("add(sum, item)", "add(item, sum)");
    std::fs::write(fixture.root.join("src/use.js"), edited).unwrap();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    assert_eq!(changed(&mut engine, json!({})), vec!["src/use.js"]);
    let diff = tools::call(&mut engine, "graph_diff", json!({"base_ref": "HEAD"})).unwrap();
    let changed_nodes = diff["nodes"]["changed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|node| node["after"]["id"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    assert!(
        changed_nodes.iter().all(|id| id.contains("src/use.js")),
        "{diff}"
    );
}

#[test]
fn text_attributes_convert_and_minus_text_compares_bytes() {
    let fixture = crlf_checkout(Some("* text=auto eol=lf\nsrc/legacy.js -text\n"));
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    // Git itself reports legacy.js: `-text` stores the CRLF bytes as they are.
    assert_eq!(changed(&mut engine, json!({})), vec!["src/legacy.js"]);
}

#[test]
fn an_older_base_reports_only_the_real_edit() {
    let fixture = crlf_checkout(None);
    let edited = std::fs::read_to_string(fixture.root.join("src/use.js"))
        .unwrap()
        .replace("add(sum, item)", "add(item, sum)");
    std::fs::write(fixture.root.join("src/use.js"), edited).unwrap();
    git(&fixture.root, &["add", "src/use.js"]);
    git(
        &fixture.root,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-qm",
            "swap",
        ],
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    assert_eq!(changed(&mut engine, json!({})), Vec::<String>::new());
    assert_eq!(
        changed(&mut engine, json!({"base_ref": "HEAD~1"})),
        vec!["src/use.js"]
    );
}

#[test]
fn a_tracked_file_the_scan_excludes_is_not_a_removal() {
    let fixture = GitFixture::new();
    fixture.write("src/app.js", APP);
    fixture.write("src/build/helpers.js", "export const helper = 1\n");
    fixture.write("build/generated.js", "export const generated = 1\n");
    fixture.write("config/local.js", "export const local = 1\n");
    fixture.commit("baseline");
    fixture.write(".gitignore", "/config/local.js\n");
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    assert_eq!(changed(&mut engine, json!({})), Vec::<String>::new());
    let diff = tools::call(&mut engine, "graph_diff", json!({"base_ref": "HEAD"})).unwrap();
    let removed = diff["nodes"]["removed"].as_array().unwrap();
    assert!(
        removed
            .iter()
            .all(|node| !node["id"].as_str().unwrap().contains("build/")),
        "{diff}"
    );

    // Removed is a change; so is an edit to a tracked file ignored since,
    // which `git diff HEAD` still reports.
    std::fs::remove_file(fixture.root.join("src/build/helpers.js")).unwrap();
    fixture.write("config/local.js", "export const local = 2\n");
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    assert_eq!(
        changed(&mut engine, json!({})),
        vec!["config/local.js", "src/build/helpers.js"]
    );
}
