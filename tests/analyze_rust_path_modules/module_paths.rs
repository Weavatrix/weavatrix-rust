//! Rust calls resolve through the module tree the source declares.
//!
//! `spans::trim_pairs(..)`, a `pub use` re-export, `crate`/`super`/`self`
//! paths, `use .. as ..` aliases, globs, `#[path]` modules and `Type::assoc`
//! all name one item. A name the file sees only through the standard library
//! or another crate never binds to a repository declaration that shares it.

use crate::language_fixture::Fixture;
use weavatrix_rust::{Analyzer, EdgeKind, Snapshot};

pub(crate) fn analyze(files: &[(&str, &str)]) -> Snapshot {
    let fixture = Fixture::new();
    for (path, contents) in files {
        fixture.write(path, contents);
    }
    Analyzer::default().analyze(&fixture.root).unwrap()
}

/// The id of the one symbol with this label declared in this file.
pub(crate) fn symbol(snapshot: &Snapshot, file: &str, label: &str) -> String {
    let found = snapshot
        .nodes
        .iter()
        .filter(|node| {
            node.label == label && node.span.as_ref().is_some_and(|span| span.file == file)
        })
        .collect::<Vec<_>>();
    assert_eq!(found.len(), 1, "{label} in {file}: {found:#?}");
    found[0].id.to_string()
}

pub(crate) fn edges<'a>(
    snapshot: &'a Snapshot,
    kind: &EdgeKind,
    from: &str,
    to: &str,
) -> Vec<&'a weavatrix_rust::Edge> {
    snapshot
        .edges
        .iter()
        .filter(|edge| {
            edge.kind == *kind && edge.source.as_str() == from && edge.target.as_str() == to
        })
        .collect()
}

#[test]
fn a_child_module_call_is_a_call_and_not_a_module_reference() {
    let snapshot = analyze(&[
        ("src/lib.rs", "mod agent;\nmod clones;\n"),
        (
            "src/clones/mod.rs",
            "mod spans;\n\npub fn duplicates() -> usize {\n    spans::trim_pairs(1)\n}\n",
        ),
        (
            "src/clones/spans.rs",
            "pub fn trim_pairs(value: usize) -> usize {\n    value\n}\n",
        ),
        (
            "src/agent/mod.rs",
            "mod impact;\n\npub fn change_impact() -> u32 {\n    impact::change_impact()\n}\n",
        ),
        (
            "src/agent/impact.rs",
            "pub fn change_impact() -> u32 {\n    1\n}\n",
        ),
    ]);
    let duplicates = symbol(&snapshot, "src/clones/mod.rs", "duplicates");
    let trim_pairs = symbol(&snapshot, "src/clones/spans.rs", "trim_pairs");
    let call = edges(&snapshot, &EdgeKind::Calls, &duplicates, &trim_pairs);
    assert_eq!(call.len(), 1, "spans::trim_pairs(1) is a call: {call:#?}");
    assert_eq!(
        call[0].provenance.detail.as_deref(),
        Some("resolved through an import of the defining module"),
        "`mod spans;` imports the defining file, as `use spans::trim_pairs` would"
    );
    let module = symbol(&snapshot, "src/clones/mod.rs", "spans");
    assert!(
        edges(&snapshot, &EdgeKind::References, &duplicates, &module).is_empty(),
        "the module reference only restates the resolved call"
    );

    let outer = symbol(&snapshot, "src/agent/mod.rs", "change_impact");
    let inner = symbol(&snapshot, "src/agent/impact.rs", "change_impact");
    assert_eq!(edges(&snapshot, &EdgeKind::Calls, &outer, &inner).len(), 1);
    assert!(
        edges(&snapshot, &EdgeKind::Calls, &outer, &outer).is_empty(),
        "impact::change_impact() inside fn change_impact is not recursion"
    );
}

#[test]
fn a_call_through_a_pub_use_reexport_reaches_the_definition() {
    let snapshot = analyze(&[
        ("src/lib.rs", "mod operations;\n"),
        (
            "src/operations/mod.rs",
            "mod workflow;\n\npub fn dispatch(name: &str) -> u32 {\n    match name {\n        \"change_impact\" => workflow::change_impact(),\n        _ => 0,\n    }\n}\n",
        ),
        (
            "src/operations/workflow/mod.rs",
            "mod change;\n\npub(super) use change::change_impact;\n",
        ),
        (
            "src/operations/workflow/change/mod.rs",
            "pub(in crate::operations) fn change_impact() -> u32 {\n    7\n}\n",
        ),
    ]);
    let dispatch = symbol(&snapshot, "src/operations/mod.rs", "dispatch");
    let change_impact = symbol(
        &snapshot,
        "src/operations/workflow/change/mod.rs",
        "change_impact",
    );
    assert_eq!(
        edges(&snapshot, &EdgeKind::Calls, &dispatch, &change_impact).len(),
        1
    );
}

#[test]
fn crate_super_self_and_aliased_paths_name_the_same_item() {
    let snapshot = analyze(&[
        ("src/lib.rs", "mod a;\nmod b;\n"),
        ("src/a.rs", "pub fn helper() {}\n"),
        (
            "src/b.rs",
            "use crate::a as alias;\nuse crate::a::helper as renamed;\n\nfn local() {}\n\npub fn uses() {\n    super::a::helper();\n    crate::a::helper();\n    alias::helper();\n    renamed();\n    self::local();\n}\n",
        ),
    ]);
    let uses = symbol(&snapshot, "src/b.rs", "uses");
    let helper = symbol(&snapshot, "src/a.rs", "helper");
    let local = symbol(&snapshot, "src/b.rs", "local");
    assert_eq!(edges(&snapshot, &EdgeKind::Calls, &uses, &helper).len(), 4);
    assert_eq!(edges(&snapshot, &EdgeKind::Calls, &uses, &local).len(), 1);
}

#[test]
fn glob_imports_and_path_attribute_modules_resolve() {
    let snapshot = analyze(&[
        ("src/lib.rs", "mod tc;\nmod user;\nmod util;\n"),
        ("src/util.rs", "pub fn shared() {}\n"),
        (
            "src/user.rs",
            "use crate::util::*;\n\npub fn go() {\n    shared();\n}\n",
        ),
        (
            "src/tc/mod.rs",
            "#[path = \"brokers/amqp.rs\"]\nmod amqp;\n#[path = \"scan/syntax.rs\"]\nmod syntax;\n\nuse syntax::first_value;\n",
        ),
        (
            "src/tc/brokers/amqp.rs",
            "use super::first_value;\n\npub fn detect() {\n    first_value();\n}\n",
        ),
        ("src/tc/scan/syntax.rs", "pub fn first_value() {}\n"),
    ]);
    let go = symbol(&snapshot, "src/user.rs", "go");
    let shared = symbol(&snapshot, "src/util.rs", "shared");
    assert_eq!(edges(&snapshot, &EdgeKind::Calls, &go, &shared).len(), 1);
    let detect = symbol(&snapshot, "src/tc/brokers/amqp.rs", "detect");
    let first_value = symbol(&snapshot, "src/tc/scan/syntax.rs", "first_value");
    assert_eq!(
        edges(&snapshot, &EdgeKind::Calls, &detect, &first_value).len(),
        1
    );
}

#[test]
fn associated_functions_resolve_through_their_type() {
    let snapshot = analyze(&[
        (
            "src/lib.rs",
            "mod store;\n\nuse store::Store;\n\npub fn run() {\n    let _ = Store::open();\n}\n",
        ),
        (
            "src/store.rs",
            "pub struct Store;\n\nimpl Store {\n    pub fn open() -> Self {\n        Self::empty()\n    }\n\n    fn empty() -> Self {\n        Store\n    }\n}\n",
        ),
    ]);
    let run = symbol(&snapshot, "src/lib.rs", "run");
    let open = symbol(&snapshot, "src/store.rs", "open");
    let empty = symbol(&snapshot, "src/store.rs", "empty");
    assert_eq!(edges(&snapshot, &EdgeKind::Calls, &run, &open).len(), 1);
    assert_eq!(edges(&snapshot, &EdgeKind::Calls, &open, &empty).len(), 1);
}

#[test]
fn standard_and_external_names_never_bind_to_a_same_named_repository_type() {
    let snapshot = analyze(&[
        (
            "src/lib.rs",
            "mod external;\nmod model;\nmod plain;\nmod typed;\n",
        ),
        (
            "src/model.rs",
            "pub type Result<T> = std::result::Result<T, String>;\npub struct Value;\n",
        ),
        (
            "src/plain.rs",
            "use crate::model::Value;\n\npub fn parse(_: Value) -> Result<(), String> {\n    Ok(())\n}\n",
        ),
        (
            "src/typed.rs",
            "use crate::model::Result;\n\npub fn checked() -> Result<u8> {\n    Ok(1)\n}\n",
        ),
        (
            "src/external.rs",
            "use serde_json::Value;\n\npub fn raw(_: Value) {}\n",
        ),
    ]);
    let result = symbol(&snapshot, "src/model.rs", "Result");
    let value = symbol(&snapshot, "src/model.rs", "Value");
    let parse = symbol(&snapshot, "src/plain.rs", "parse");
    let checked = symbol(&snapshot, "src/typed.rs", "checked");
    let raw = symbol(&snapshot, "src/external.rs", "raw");
    assert!(
        edges(&snapshot, &EdgeKind::References, &parse, &result).is_empty(),
        "a bare Result the file never imports is the prelude's"
    );
    assert_eq!(
        edges(&snapshot, &EdgeKind::References, &parse, &value).len(),
        1
    );
    assert_eq!(
        edges(&snapshot, &EdgeKind::References, &checked, &result).len(),
        1
    );
    assert!(
        edges(&snapshot, &EdgeKind::References, &raw, &value).is_empty(),
        "serde_json::Value is not this repository's Value"
    );
}
