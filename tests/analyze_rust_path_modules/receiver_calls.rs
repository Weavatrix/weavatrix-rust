//! Method calls through a receiver, calls written inside `json!` and the
//! assertion macros, and items declared once per `#[cfg]` variant.
//!
//! Each case binds only what the source proves: the implementing type of
//! `self`, the declared type of a parameter or `let`, or the one repository
//! method of a name whose type the calling file can name. A declared type
//! that is not a repository type never falls back to a same-named method.

use crate::language_fixture::Fixture;
use weavatrix_rust::{Analyzer, EdgeKind, Snapshot};

const STATE: &str = r"
pub struct State;
pub struct Other;

impl State {
    pub fn snapshot(&self) -> u32 {
        self.revision()
    }

    pub fn distinctive_report(&self) -> u32 {
        1
    }

    pub fn shared(&self) -> u32 {
        2
    }
}

impl Other {
    pub fn shared(&self) -> u32 {
        3
    }
}
";

const REVISION: &str = r"
use crate::state::State;

impl State {
    pub fn revision(&self) -> u32 {
        4
    }
}
";

const CALLERS: &str = r#"
use crate::state::State;
use crate::history;

pub struct Graph;

pub fn typed(state: &State) -> u32 {
    let total = state.snapshot();
    let state = state.shared();
    state.shared() + total
}

pub fn untyped(items: Vec<State>) -> u32 {
    let mut total = 0;
    for first in items {
        total += first.distinctive_report() + first.len();
    }
    total
}

pub fn declared_elsewhere(graph: &Graph) -> u32 {
    graph.distinctive_report()
}

pub fn derived(source: Vec<u32>) -> u32 {
    let copy = source.clone();
    source.clone().distinctive_report() + copy.distinctive_report()
}

pub fn chained(state: &State) -> u32 {
    state
        .snapshot()
}

pub fn reported() -> String {
    format!("{}", json!({"changes": history::changes(), "list": [helper()]}))
}

fn helper() -> u32 {
    5
}

#[cfg(test)]
mod tests {
    use super::helper;

    #[test]
    fn checks() {
        assert_eq!(helper(), 5);
    }
}

pub fn paired(first: &Graph, second: &Graph) -> u32 {
    let mut total = 0;
    for graph in [first, second] {
        total += graph.distinctive_report();
    }
    total
}
"#;

const HISTORY: &str = r#"
#[cfg(feature = "git")]
pub fn changes() -> u32 {
    changes()
}

#[cfg(not(feature = "git"))]
pub fn changes() -> u32 {
    0
}
"#;

fn analyze() -> Snapshot {
    let fixture = Fixture::new();
    fixture.write(
        "src/lib.rs",
        "mod state;\nmod revision;\nmod callers;\nmod history;\n",
    );
    fixture.write("src/state.rs", STATE);
    fixture.write("src/revision.rs", REVISION);
    fixture.write("src/callers.rs", CALLERS);
    fixture.write("src/history.rs", HISTORY);
    Analyzer::default().analyze(&fixture.root).unwrap()
}

fn id(snapshot: &Snapshot, file: &str, label: &str, line: u32) -> String {
    snapshot
        .nodes
        .iter()
        .find(|node| {
            node.label == label
                && node
                    .span
                    .as_ref()
                    .is_some_and(|span| span.file.as_str() == file && span.start.line == line)
        })
        .unwrap_or_else(|| panic!("{label} at {file}:{line}"))
        .id
        .to_string()
}

/// The detail and call line of every calls edge between the two nodes.
fn calls(snapshot: &Snapshot, from: &str, to: &str) -> Vec<(String, u32)> {
    snapshot
        .edges
        .iter()
        .filter(|edge| {
            edge.kind == EdgeKind::Calls
                && edge.source.as_str() == from
                && edge.target.as_str() == to
        })
        .map(|edge| {
            let line = edge
                .provenance
                .span
                .as_ref()
                .map_or(0, |span| span.start.line);
            (edge.provenance.detail.clone().unwrap_or_default(), line)
        })
        .collect()
}

const TYPED: &str = "resolved through the receiver's declared type";
const UNIQUE: &str = "resolved as the only repository method of this name";
const SELF: &str = "resolved as a method on the implementing type";

#[test]
fn a_declared_receiver_type_binds_its_method_and_a_shadowing_let_ends_it() {
    let snapshot = analyze();
    let typed = id(&snapshot, "src/callers.rs", "typed", 7);
    let snapshot_method = id(&snapshot, "src/state.rs", "snapshot", 6);
    let state_shared = id(&snapshot, "src/state.rs", "shared", 14);
    let other_shared = id(&snapshot, "src/state.rs", "shared", 20);

    assert_eq!(
        calls(&snapshot, &typed, &snapshot_method),
        [(TYPED.to_owned(), 8)]
    );
    // `let state = state.shared();` reads the parameter; the later
    // `state.shared()` is on the untyped `let`, and two types define it.
    assert_eq!(
        calls(&snapshot, &typed, &state_shared),
        [(TYPED.to_owned(), 9)]
    );
    assert!(calls(&snapshot, &typed, &other_shared).is_empty());
}

#[test]
fn self_binds_a_method_of_the_same_type_in_another_file() {
    let snapshot = analyze();
    let snapshot_method = id(&snapshot, "src/state.rs", "snapshot", 6);
    let revision = id(&snapshot, "src/revision.rs", "revision", 5);

    assert_eq!(
        calls(&snapshot, &snapshot_method, &revision),
        [(SELF.to_owned(), 7)]
    );
}

#[test]
fn an_unknown_receiver_binds_only_a_unique_uncommon_method_of_a_type_in_scope() {
    let snapshot = analyze();
    let untyped = id(&snapshot, "src/callers.rs", "untyped", 13);
    let report = id(&snapshot, "src/state.rs", "distinctive_report", 10);
    let edge = snapshot
        .edges
        .iter()
        .find(|edge| edge.source.as_str() == untyped && edge.target.as_str() == report)
        .expect("first.distinctive_report() names the one method of that name");
    assert_eq!(edge.provenance.detail.as_deref(), Some(UNIQUE));
    assert_eq!(
        format!("{:?}", edge.provenance.confidence),
        "Medium",
        "a unique name is weaker evidence than a declared type"
    );
    assert!(
        snapshot
            .edges
            .iter()
            .all(|edge| edge.source.as_str() != untyped || !edge.target.as_str().contains("len")),
        "a standard-library method name never binds by uniqueness"
    );
}

#[test]
fn a_declared_type_outside_the_repository_methods_never_falls_back() {
    let snapshot = analyze();
    let declared = id(&snapshot, "src/callers.rs", "declared_elsewhere", 21);
    let report = id(&snapshot, "src/state.rs", "distinctive_report", 10);

    assert!(
        calls(&snapshot, &declared, &report).is_empty(),
        "`graph: &Graph` says which type it is, and Graph has no such method"
    );
    let derived = id(&snapshot, "src/callers.rs", "derived", 25);
    assert!(
        calls(&snapshot, &derived, &report).is_empty(),
        "what another method returned is not bound by a unique name"
    );
    let paired = id(&snapshot, "src/callers.rs", "paired", 53);
    assert!(
        calls(&snapshot, &paired, &report).is_empty(),
        "`for graph in [first, second]` iterates two `&Graph` locals"
    );
}

#[test]
fn a_chained_call_is_located_at_the_method_name() {
    let snapshot = analyze();
    let chained = id(&snapshot, "src/callers.rs", "chained", 30);
    let snapshot_method = id(&snapshot, "src/state.rs", "snapshot", 6);

    assert_eq!(
        calls(&snapshot, &chained, &snapshot_method),
        [(TYPED.to_owned(), 32)]
    );
}

#[test]
fn json_and_assertion_bodies_and_cfg_variants_are_call_sites() {
    let snapshot = analyze();
    let reported = id(&snapshot, "src/callers.rs", "reported", 35);
    let helper = id(&snapshot, "src/callers.rs", "helper", 39);
    let checks = id(&snapshot, "src/callers.rs", "checks", 48);
    let git = id(&snapshot, "src/history.rs", "changes", 3);
    let fallback = id(&snapshot, "src/history.rs", "changes", 8);

    assert_eq!(calls(&snapshot, &reported, &helper).len(), 1);
    assert_eq!(calls(&snapshot, &checks, &helper).len(), 1);
    assert_eq!(calls(&snapshot, &reported, &git).len(), 1);
    assert_eq!(calls(&snapshot, &reported, &fallback).len(), 1);
    // A variant calling its own name reaches only itself.
    assert_eq!(calls(&snapshot, &git, &git).len(), 1);
    assert!(calls(&snapshot, &git, &fallback).is_empty());
}
