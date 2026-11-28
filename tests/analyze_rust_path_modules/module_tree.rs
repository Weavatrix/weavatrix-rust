//! Rust imports follow the module tree rustc builds, not the file layout.
//!
//! A `#[path]` module is named by its module name from a sibling file, a
//! file loaded through `#[path]` keeps its own children beside it, `#[path]`
//! inside an inline module starts from that module's directory, and a
//! `crate`/`self`/`super` path never becomes an external package.

use crate::language_fixture::Fixture;
use crate::module_paths::{analyze, edges, symbol};
use blazingly_json::json;
use weavatrix_rust::{EdgeKind, NodeKind, Snapshot, Weavatrix, tools};

fn imports(snapshot: &Snapshot, from: &str, to: &str) -> bool {
    !edges(
        snapshot,
        &EdgeKind::Imports,
        &format!("file:{from}"),
        &format!("file:{to}"),
    )
    .is_empty()
}

#[test]
fn a_path_attribute_module_is_named_by_its_module_name_through_super() {
    let snapshot = analyze(&[
        ("src/lib.rs", "mod health;\n"),
        (
            "src/health/mod.rs",
            "mod audit;\n#[path = \"graph/cycles.rs\"]\nmod cycles;\n#[path = \"deps/dependencies.rs\"]\nmod dependencies;\n",
        ),
        (
            "src/health/audit.rs",
            "use super::{cycles, dependencies};\n\npub fn audit() {\n    cycles::find();\n    dependencies::scan();\n}\n",
        ),
        ("src/health/graph/cycles.rs", "pub fn find() {}\n"),
        ("src/health/deps/dependencies.rs", "pub fn scan() {}\n"),
    ]);
    let audit = "src/health/audit.rs";
    assert!(imports(&snapshot, audit, "src/health/graph/cycles.rs"));
    assert!(imports(&snapshot, audit, "src/health/deps/dependencies.rs"));
    assert!(
        !imports(&snapshot, audit, "src/health/mod.rs"),
        "`use super::cycles` names the module file, not the declaring file"
    );
    let caller = symbol(&snapshot, audit, "audit");
    let find = symbol(&snapshot, "src/health/graph/cycles.rs", "find");
    assert_eq!(edges(&snapshot, &EdgeKind::Calls, &caller, &find).len(), 1);
}

/// rustc treats a `#[path]`-loaded file as a `mod.rs`: `mod inner;` in
/// `loaded.rs` is `src/inner.rs`, never `src/loaded/inner.rs`.
#[test]
fn a_nested_mod_in_a_path_loaded_file_resolves_beside_it() {
    let fixture = Fixture::new();
    for (path, contents) in [
        (
            "src/main.rs",
            "#[path = \"loaded.rs\"]\nmod loaded_mod;\n\nfn main() {\n    loaded_mod::go();\n}\n",
        ),
        (
            "src/loaded.rs",
            "mod inner;\nuse inner::deep;\n\npub fn go() {\n    deep();\n}\n",
        ),
        ("src/inner.rs", "pub fn deep() {}\n"),
        ("src/loaded/inner.rs", "pub fn deep() {}\n"),
    ] {
        fixture.write(path, contents);
    }
    let snapshot = weavatrix_rust::Analyzer::default()
        .analyze(&fixture.root)
        .unwrap();
    assert!(imports(&snapshot, "src/loaded.rs", "src/inner.rs"));
    assert!(!imports(&snapshot, "src/loaded.rs", "src/loaded/inner.rs"));
    let go = symbol(&snapshot, "src/loaded.rs", "go");
    let deep = symbol(&snapshot, "src/inner.rs", "deep");
    assert_eq!(edges(&snapshot, &EdgeKind::Calls, &go, &deep).len(), 1);

    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(&mut engine, "find_dead_code", json!({"min_confidence": 0})).unwrap();
    let dead = report["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["node"]["id"].as_str())
        .filter(|id| id.contains("src/inner.rs"))
        .collect::<Vec<_>>();
    assert!(dead.is_empty(), "src/inner.rs is reachable: {dead:?}");
}

#[test]
fn super_self_and_crate_paths_never_become_packages() {
    let snapshot = analyze(&[
        ("src/lib.rs", "mod agent;\n"),
        (
            "src/agent/mod.rs",
            "#[path = \"ingest/catalog.rs\"]\nmod catalog;\nmod detect;\n",
        ),
        ("src/agent/detect.rs", "pub fn file_name() {}\n"),
        (
            "src/agent/ingest/catalog.rs",
            "use super::detect::{self, file_name};\nuse crate::agent::detect as found;\n\npub fn decode() {\n    file_name();\n    detect::file_name();\n    found::file_name();\n}\n",
        ),
        (
            "tools/orphan.rs",
            "use super::missing::Thing;\nuse self::gone::Other;\nuse crate::absent::Item;\n",
        ),
    ]);
    assert!(imports(
        &snapshot,
        "src/agent/ingest/catalog.rs",
        "src/agent/detect.rs"
    ));
    let packages = snapshot
        .nodes
        .iter()
        .filter(|node| node.kind == NodeKind::Package)
        .map(|node| node.id.to_string())
        .collect::<Vec<_>>();
    assert!(packages.is_empty(), "{packages:?}");
}

/// `#[path]` inside an inline module starts from that module's directory;
/// on an inline module at file level it starts from the file's directory,
/// even in a non-`mod.rs` file whose children live in `src/plain/`.
#[test]
fn path_attributes_inside_inline_modules_follow_rustc() {
    let snapshot = analyze(&[
        (
            "src/lib.rs",
            "mod plain;\nmod outer {\n    #[path = \"renamed.rs\"]\n    mod leaf;\n}\n#[path = \"elsewhere\"]\nmod moved {\n    mod deep;\n}\n",
        ),
        ("src/outer/renamed.rs", "pub fn leaf() {}\n"),
        ("src/elsewhere/deep.rs", "pub fn deep() {}\n"),
        (
            "src/plain.rs",
            "mod inner {\n    #[path = \"x.rs\"]\n    mod leaf;\n    mod child;\n}\n#[path = \"top\"]\nmod lifted {\n    mod y;\n}\n",
        ),
        ("src/plain/inner/x.rs", "pub fn x() {}\n"),
        ("src/plain/inner/child.rs", "pub fn child() {}\n"),
        ("src/top/y.rs", "pub fn y() {}\n"),
        ("src/plain/top/y.rs", "pub fn decoy() {}\n"),
    ]);
    assert!(imports(&snapshot, "src/lib.rs", "src/outer/renamed.rs"));
    assert!(imports(&snapshot, "src/lib.rs", "src/elsewhere/deep.rs"));
    assert!(imports(&snapshot, "src/plain.rs", "src/plain/inner/x.rs"));
    assert!(imports(
        &snapshot,
        "src/plain.rs",
        "src/plain/inner/child.rs"
    ));
    assert!(imports(&snapshot, "src/plain.rs", "src/top/y.rs"));
    assert!(!imports(&snapshot, "src/plain.rs", "src/plain/top/y.rs"));
}

/// A local shadows every item of its name: `seen.push(key)` passes the loop
/// binding, not the imported module's `fn key`. A function passed by value
/// is still a reference.
#[test]
fn a_local_passed_to_a_method_is_not_a_reference_to_a_same_named_item() {
    let snapshot = analyze(&[
        (
            "src/lib.rs",
            "mod rows;\nuse rows::label;\n\nfn double(value: u32) -> u32 {\n    value * 2\n}\n\npub fn scan(seen: &mut Vec<u32>) -> Vec<u32> {\n    for key in [1u32, 2] {\n        seen.push(key);\n    }\n    label();\n    seen.iter().copied().map(double).collect()\n}\n",
        ),
        (
            "src/rows.rs",
            "pub fn label() {}\n\npub fn key() -> u32 {\n    0\n}\n",
        ),
    ]);
    let scan = symbol(&snapshot, "src/lib.rs", "scan");
    let key = symbol(&snapshot, "src/rows.rs", "key");
    let double = symbol(&snapshot, "src/lib.rs", "double");
    assert!(edges(&snapshot, &EdgeKind::References, &scan, &key).is_empty());
    assert_eq!(
        edges(&snapshot, &EdgeKind::References, &scan, &double).len(),
        1
    );
}
