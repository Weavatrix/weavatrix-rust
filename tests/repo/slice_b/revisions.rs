//! Git revision syntax through the one engine resolver, checked against
//! `git rev-parse` and `git rev-list` on the same fixture.

#![cfg(feature = "git")]

use crate::support::GitFixture;
use blazingly_json::{Value, json};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;
use weavatrix_rust::{Weavatrix, tools};

pub(super) fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "tag.gpgsign=false",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// main: A - C - M (merge of side), side: A - B. Tags v1 (light, A) and v2
/// (annotated, C); origin/main = C with origin/HEAD pointing at it; every
/// ref packed.
pub(super) fn merged_fixture() -> GitFixture {
    let fixture = GitFixture::new();
    fixture.write("src/a.js", "export const a = 1;\n");
    fixture.commit("A");
    let main = git(&fixture.root, &["symbolic-ref", "--short", "HEAD"]);
    git(&fixture.root, &["tag", "v1"]);
    git(&fixture.root, &["checkout", "-qb", "side"]);
    fixture.write("src/b.js", "export const b = 1;\n");
    fixture.commit("B");
    git(&fixture.root, &["checkout", "-q", &main]);
    fixture.write("src/c.js", "export const c = 1;\n");
    fixture.commit("C");
    git(&fixture.root, &["tag", "-a", "v2", "-m", "release two"]);
    git(
        &fixture.root,
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    );
    git(
        &fixture.root,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    git(
        &fixture.root,
        &["merge", "-q", "--no-ff", "side", "-m", "M"],
    );
    git(&fixture.root, &["pack-refs", "--all"]);
    fixture
}

fn history(engine: &mut Weavatrix, revision: &str) -> Result<Value, String> {
    tools::call(
        engine,
        "git_history",
        json!({"revision": revision, "max_commits": 50}),
    )
}

#[test]
fn every_supported_spelling_resolves_to_the_commit_git_names() {
    let fixture = merged_fixture();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let short = git(&fixture.root, &["rev-parse", "--short=7", "side"]);
    for spec in [
        "HEAD",
        "@",
        "origin/main",
        "remotes/origin/main",
        "refs/remotes/origin/main",
        "origin",
        "v1",
        "v2",
        "tags/v2",
        "side",
        "HEAD^",
        "HEAD^2",
        "HEAD^2^",
        "HEAD~1",
        "HEAD^2~1",
        "HEAD~0",
        "v2^{commit}",
        "v2^0",
        short.as_str(),
    ] {
        let expected = git(&fixture.root, &["rev-parse", &format!("{spec}^{{commit}}")]);
        let report = history(&mut engine, spec).unwrap_or_else(|error| panic!("{spec}: {error}"));
        assert_eq!(report["revision"], json!(expected), "{spec}");
    }
    // C, the merge's first parent, has one parent, as `git rev-parse` agrees.
    let missing = history(&mut engine, "HEAD^^2").unwrap_err();
    assert!(missing.contains("no parent 2"), "{missing}");
}

#[test]
fn a_range_lists_exactly_the_commits_git_rev_list_lists() {
    let fixture = merged_fixture();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    for spec in ["origin/main..HEAD", "v1..side", "HEAD..v1", "v1.."] {
        let expected = git(&fixture.root, &["rev-list", spec])
            .lines()
            .map(str::to_owned)
            .collect::<BTreeSet<_>>();
        let report = history(&mut engine, spec).unwrap_or_else(|error| panic!("{spec}: {error}"));
        let listed = report["commits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|commit| commit["id"].as_str().unwrap().to_owned())
            .collect::<BTreeSet<_>>();
        assert_eq!(listed, expected, "{spec}: {report}");
        assert_eq!(report["range"]["spec"], json!(spec));
    }
    let symmetric = history(&mut engine, "v1...HEAD").unwrap_err();
    assert!(symmetric.contains("symmetric"), "{symmetric}");
}

#[test]
fn a_range_is_split_where_two_revisions_are_compared_and_refused_elsewhere() {
    let fixture = merged_fixture();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let base = git(&fixture.root, &["rev-parse", "origin/main"]);
    let head = git(&fixture.root, &["rev-parse", "HEAD"]);
    let diff = tools::call(
        &mut engine,
        "graph_diff",
        json!({"base_ref": "origin/main..HEAD"}),
    )
    .unwrap();
    assert_eq!(diff["base"], json!(base), "{diff}");
    assert_eq!(diff["head"], json!(head), "{diff}");

    let both = tools::call(
        &mut engine,
        "graph_diff",
        json!({"base_ref": "origin/main..HEAD", "head_ref": "HEAD"}),
    )
    .unwrap_err();
    assert!(both.contains("already a range"), "{both}");

    let impact = tools::call(
        &mut engine,
        "change_impact",
        json!({"base": "origin/main..HEAD"}),
    )
    .unwrap();
    assert_eq!(impact["git"]["base"], json!(base), "{impact}");
    assert_eq!(impact["git"]["head"], json!(head), "{impact}");

    let blob = tools::call(
        &mut engine,
        "git_read_blob",
        json!({"path": "src/a.js", "revision": "v1..HEAD"}),
    )
    .unwrap_err();
    assert!(blob.contains("is a range"), "{blob}");
}

#[test]
fn objects_resolve_by_abbreviation_loose_and_packed() {
    let fixture = merged_fixture();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let blob = git(&fixture.root, &["rev-parse", "v1:src/a.js"]);
    for round in ["loose", "packed"] {
        if round == "packed" {
            git(&fixture.root, &["repack", "-adq"]);
            engine = Weavatrix::open(&fixture.root).unwrap();
        }
        let report = tools::call(&mut engine, "git_read_blob", json!({"oid": &blob[..6]})).unwrap();
        assert_eq!(report["oid"], json!(blob), "{round}: {report}");
        assert_eq!(report["lines"], json!(["export const a = 1;"]), "{round}");
    }
    let tag = tools::call(&mut engine, "git_read_blob", json!({"oid": "v2"})).unwrap_err();
    assert!(tag.contains("tag object"), "{tag}");
}

#[test]
fn an_ambiguous_abbreviation_lists_its_candidates_instead_of_guessing() {
    let fixture = GitFixture::new();
    fixture.write("src/a.js", "export const a = 1;\n");
    fixture.commit("A");
    // 1,200 packed blobs through one fast-import stream, rather than 1,200
    // working-tree files the engine would then scan.
    let mut stream = String::new();
    for index in 0..1_200 {
        let body = format!("{index}\n");
        writeln!(stream, "blob\ndata {}\n{body}", body.len()).unwrap();
    }
    let mut import = Command::new("git")
        .args(["fast-import", "--quiet"])
        .current_dir(&fixture.root)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(&mut import.stdin.take().unwrap(), stream.as_bytes()).unwrap();
    assert!(import.wait().unwrap().success());
    let objects = git(
        &fixture.root,
        &[
            "cat-file",
            "--batch-all-objects",
            "--batch-check=%(objectname)",
        ],
    );
    let mut ids = objects.lines().collect::<Vec<_>>();
    ids.sort_unstable();
    let pair = ids
        .windows(2)
        .find(|pair| pair[0][..4] == pair[1][..4])
        .expect("1,200 objects share a four-character prefix");
    let prefix = &pair[0][..4];
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let error = history(&mut engine, prefix).unwrap_err();
    assert!(error.contains("ambiguous"), "{error}");
    for candidate in ids.iter().filter(|id| id.starts_with(prefix)) {
        assert!(
            error.contains(candidate),
            "{candidate} missing from {error}"
        );
    }
    let unknown = history(&mut engine, "nosuchref").unwrap_err();
    assert!(unknown.contains("unknown revision"), "{unknown}");
}
