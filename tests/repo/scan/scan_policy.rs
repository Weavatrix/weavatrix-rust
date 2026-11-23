//! One directory policy for every walk: output names are skipped only at the
//! repository root, package stores and agent worktrees at any depth, and
//! whatever the policy prunes that still holds source is named in the answer.

use crate::support::GitFixture;
use blazingly_json::json;
use weavatrix_rust::{Weavatrix, tools};

fn fixture() -> GitFixture {
    let fixture = GitFixture::new();
    fixture.write(
        "src/build/helpers.js",
        "export function buildHelper() { return 1 }\n",
    );
    fixture.write(
        "src/index.js",
        "import { buildHelper } from './build/helpers.js'\nexport const run = () => buildHelper()\n",
    );
    fixture.write("packages/web/dist/bundle.js", "export const bundled = 2\n");
    fixture.write(
        "build/out.js",
        "export function buildHelper() { return 3 }\n",
    );
    fixture.write("dist/out.js", "export const shipped = 4\n");
    fixture.write("node_modules/left/index.js", "module.exports = 5\n");
    // The probe looks beside walked directories, so `web/` holds a source file.
    fixture.write("web/app.js", "export const web = 6\n");
    fixture.write("web/node_modules/right/index.js", "module.exports = 6\n");
    fixture.write("vendor/lib.js", "export const vendored = 7\n");
    fixture.write(".gitignore", "/vendor/\n");
    fixture.write(
        ".worktrees/copy/src/build/helpers.js",
        "export function buildHelper() { return 1 }\n",
    );
    fixture
}

fn has_node(engine: &mut Weavatrix, label: &str) -> bool {
    tools::call(engine, "get_node", json!({"label": label})).is_ok()
}

#[test]
fn nested_output_names_are_source_and_root_output_is_not() {
    let fixture = fixture();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    assert!(has_node(&mut engine, "src/build/helpers.js"));
    assert!(has_node(&mut engine, "packages/web/dist/bundle.js"));
    for pruned in [
        "build/out.js",
        "dist/out.js",
        "node_modules/left/index.js",
        "web/node_modules/right/index.js",
        "vendor/lib.js",
        ".worktrees/copy/src/build/helpers.js",
    ] {
        assert!(!has_node(&mut engine, pruned), "{pruned} must stay out");
    }
}

#[test]
fn graph_stats_names_pruned_directories_the_repository_does_not_ignore() {
    let fixture = fixture();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let stats = tools::call(&mut engine, "graph_stats", json!({})).unwrap();
    let exclusions = &stats["scan_exclusions"];
    // The fixed policy is in the tool description, not in every answer.
    assert!(exclusions.get("policy").is_none(), "{stats}");
    let listed = exclusions["directories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["path"].as_str().unwrap().to_owned(),
                row["reason"].as_str().unwrap().to_owned(),
                row["candidate_files"].as_u64().unwrap(),
            )
        })
        .collect::<Vec<_>>();
    // vendor/ is the repository's own choice (.gitignore), so it is not silent.
    assert_eq!(
        listed,
        vec![
            (".worktrees".to_owned(), "agent_worktree".to_owned(), 1),
            ("build".to_owned(), "root_output".to_owned(), 1),
            ("dist".to_owned(), "root_output".to_owned(), 1),
            ("node_modules".to_owned(), "package_store".to_owned(), 1),
            ("web/node_modules".to_owned(), "package_store".to_owned(), 1),
        ],
        "{stats}"
    );
    let modules = tools::call(&mut engine, "module_map", json!({})).unwrap();
    assert_eq!(modules["scan_exclusions"], stats["scan_exclusions"]);
}

#[test]
#[cfg(feature = "search")]
fn search_code_reads_the_files_the_graph_reads() {
    let fixture = fixture();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let paths = |report: &blazingly_json::Value| {
        report["matches"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["path"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let all = tools::call(
        &mut engine,
        "search_code",
        json!({"query": "function buildHelper"}),
    )
    .unwrap();
    assert_eq!(paths(&all), vec!["src/build/helpers.js"], "{all}");
    let scoped = tools::call(
        &mut engine,
        "search_code",
        json!({"query": "bundled", "glob": "packages/web/dist/**"}),
    )
    .unwrap();
    assert_eq!(
        paths(&scoped),
        vec!["packages/web/dist/bundle.js"],
        "{scoped}"
    );
    // A truncated answer keeps the first matches by repository path, not the
    // repository root's first matches ahead of every nested root.
    let first = tools::call(
        &mut engine,
        "search_code",
        json!({"query": "export", "max_results": 2}),
    )
    .unwrap();
    assert_eq!(
        paths(&first),
        vec!["packages/web/dist/bundle.js", "src/build/helpers.js"],
        "{first}"
    );
}

#[test]
fn git_local_excludes_are_honoured_and_named_and_names_are_read_exactly() {
    let fixture = GitFixture::new();
    fixture.write("src/app.js", "export const app = 1\n");
    // Excluded for Git through .git/info/exclude only, as agent tools do it.
    // That file is not in the repository, so the exclusion is named.
    fixture.write(".worktrees/copy/src/app.js", "export const app = 1\n");
    fixture.write("scratch/notes.js", "export const notes = 5\n");
    fixture.write(".git/info/exclude", "/.worktrees/\n/scratch/\n");
    // The repository's own .gitignore is its visible choice: not listed.
    fixture.write("private/keep.js", "export const kept = 6\n");
    fixture.write(".gitignore", "/private/\n");
    // The policy names `build` exactly; `Build/` is read on every platform.
    fixture.write("Build/cap.js", "export const cap = 2\n");
    // A nested agent worktree is pruned and named.
    fixture.write("tools/.claude/worktrees/a/x.js", "export const x = 3\n");
    fixture.write("tools/run.js", "export const run = 4\n");
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    assert!(has_node(&mut engine, "Build/cap.js"));
    assert!(!has_node(&mut engine, "tools/.claude/worktrees/a/x.js"));
    assert!(!has_node(&mut engine, "scratch/notes.js"));
    assert!(!has_node(&mut engine, "private/keep.js"));
    let stats = tools::call(&mut engine, "graph_stats", json!({})).unwrap();
    assert_eq!(
        stats["scan_exclusions"],
        json!({
            "directories": [
                {"path": ".worktrees", "reason": "agent_worktree", "candidate_files": 1},
                {"path": "scratch", "reason": "git_info_exclude", "candidate_files": 1},
                {"path": "tools/.claude/worktrees", "reason": "agent_worktree", "candidate_files": 1}
            ],
            "truncated": false
        }),
        "{stats}"
    );
}

#[test]
fn run_audit_says_which_classified_directories_it_did_not_read() {
    let fixture = fixture();
    fixture.write("scripts/release.js", "export const release = 8\n");
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let audit = tools::call(&mut engine, "run_audit", json!({})).unwrap();
    let scope = &audit["scope"];
    assert_eq!(
        scope["basis"],
        "dependency and runtime rules read production files only"
    );
    assert!(
        scope["classified_directories"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["path"] == "scripts" && row["files"] == 1),
        "{scope}"
    );
    assert_eq!(
        scope["scan_exclusions"]["directories"]
            .as_array()
            .map(Vec::len),
        Some(5)
    );
}

#[test]
#[cfg(feature = "lang-rust")]
fn a_rust_module_named_ci_or_build_counts_as_product_code() {
    let fixture = GitFixture::new();
    fixture.write(
        "Cargo.toml",
        "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\ntoml = \"1\"\nserde = \"1\"\n",
    );
    fixture.write(
        "src/main.rs",
        "mod build;\nmod ci;\nfn main() { ci::run(); build::run(); }\n",
    );
    fixture.write(
        "src/ci/mod.rs",
        "use toml::Table;\npub fn run() { let _ = Table::new(); }\n",
    );
    fixture.write(
        "src/build/mod.rs",
        "use serde::Serialize;\npub fn run() { let value: Option<u8> = None; value.expect(\"present\"); }\n#[derive(Serialize)]\npub struct Shape;\n",
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let audit = tools::call(&mut engine, "run_audit", json!({})).unwrap();
    let dependencies = audit["dependency_report"]["findings"].as_array().unwrap();
    assert!(
        dependencies.iter().all(|finding| !finding["id"]
            .as_str()
            .unwrap_or("")
            .starts_with("dependency.unused")),
        "{audit}"
    );
    let runtime = audit["runtime_report"]["findings"].as_array().unwrap();
    assert!(
        runtime
            .iter()
            .any(|finding| finding["file"] == "src/build/mod.rs"),
        "{audit}"
    );
}
