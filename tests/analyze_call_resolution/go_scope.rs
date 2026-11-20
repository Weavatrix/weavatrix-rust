//! Go calls bind only through the package scope the source gives them.
//!
//! `fmt.Errorf`, `json.Marshal` and `t.Errorf` used to bind to any repository
//! method that shared the final segment, which made standard-library names
//! the largest hubs of a Go repository.

#[path = "../language_fixture/mod.rs"]
mod language_fixture;

use super::*;
use language_fixture::Fixture;

const MAIN: &str = "package app

import (
\t\"encoding/json\"
\t\"fmt\"

\t\"example.com/app/core\"
)

func Run() error {
\t_, _ = json.Marshal(1)
\tiss := core.New()
\tiss.Errorf(\"x\")
\t_ = helper()
\treturn fmt.Errorf(\"y\")
}

func Use(c *counter) {
\tc.Add()
}
";

const HELPER: &str = "package app

type counter struct{}

func (c *counter) Add() {}

func (c *counter) max() int { return 0 }

type config struct{ b int }

func helper() int { return 1 }

func build() config { return config{b: helper()} }

func pick() int { return max(1, 2) }

type builder struct{}

func (b *builder) With() *builder { return b }

func newBuilder() *builder { return &builder{} }

func chain() {
\tnewBuilder().
\t\tWith()
}
";

fn go_snapshot() -> Snapshot {
    let fixture = Fixture::new();
    fixture.write("go.mod", "module example.com/app\n\ngo 1.22\n");
    fixture.write(
        "core/issue.go",
        "package core\n\ntype Issue struct{}\n\nfunc (i *Issue) Errorf(format string) {}\n\nfunc New() *Issue { return &Issue{} }\n",
    );
    fixture.write(
        "render/render.go",
        "package render\n\nfunc Marshal(v any) []byte { return nil }\n",
    );
    fixture.write("app/main.go", MAIN);
    fixture.write("app/helper.go", HELPER);
    fixture.write(
        "app/main_test.go",
        "package app\n\nimport \"testing\"\n\nfunc TestRun(t *testing.T) { t.Errorf(\"x\") }\n",
    );
    Analyzer::default().analyze(&fixture.root).unwrap()
}

fn go_node(snapshot: &Snapshot, file: &str, label: &str) -> String {
    snapshot
        .nodes
        .iter()
        .find(|node| {
            node.label == label && node.span.as_ref().is_some_and(|span| span.file == file)
        })
        .unwrap_or_else(|| panic!("{label} in {file}"))
        .id
        .to_string()
}

fn go_calls(snapshot: &Snapshot, from: &str, to: &str) -> usize {
    snapshot
        .edges
        .iter()
        .filter(|edge| {
            edge.kind == EdgeKind::Calls
                && edge.source.as_str() == from
                && edge.target.as_str() == to
        })
        .count()
}

fn incoming_calls(snapshot: &Snapshot, to: &str) -> usize {
    snapshot
        .edges
        .iter()
        .filter(|edge| edge.kind == EdgeKind::Calls && edge.target.as_str() == to)
        .count()
}

#[test]
fn standard_library_calls_never_bind_to_repository_methods() {
    let snapshot = go_snapshot();
    let marshal = go_node(&snapshot, "render/render.go", "Marshal");
    let errorf = go_node(&snapshot, "core/issue.go", "Errorf");
    assert_eq!(
        incoming_calls(&snapshot, &marshal),
        0,
        "json.Marshal is not render.Marshal"
    );
    let sites = snapshot
        .edges
        .iter()
        .filter(|edge| edge.kind == EdgeKind::Calls && edge.target.as_str() == errorf)
        .filter_map(|edge| edge.provenance.span.as_ref())
        .map(|span| (span.file.as_str(), span.start.line))
        .collect::<Vec<_>>();
    assert_eq!(
        sites,
        [("app/main.go", 13)],
        "only iss.Errorf on a value of the imported core package; fmt.Errorf and t.Errorf are not Issue.Errorf"
    );
}

#[test]
fn repository_package_imports_and_package_scope_still_resolve() {
    let snapshot = go_snapshot();
    let run = go_node(&snapshot, "app/main.go", "Run");
    let new = go_node(&snapshot, "core/issue.go", "New");
    let add = go_node(&snapshot, "app/helper.go", "Add");
    let helper = go_node(&snapshot, "app/helper.go", "helper");
    let user = go_node(&snapshot, "app/main.go", "Use");
    assert_eq!(
        go_calls(&snapshot, &run, &new),
        1,
        "core.New through the module import"
    );
    assert_eq!(
        go_calls(&snapshot, &user, &add),
        1,
        "the one Add method of the package"
    );
    assert_eq!(
        go_calls(&snapshot, &run, &helper),
        1,
        "a bare call in the same package"
    );

    let build = go_node(&snapshot, "app/helper.go", "build");
    assert_eq!(
        go_calls(&snapshot, &build, &helper),
        1,
        "`b: helper()` is a composite-literal value, not a member of `b`"
    );
    let chain = go_node(&snapshot, "app/helper.go", "chain");
    let with = go_node(&snapshot, "app/helper.go", "With");
    assert_eq!(
        go_calls(&snapshot, &chain, &with),
        1,
        "a selector continued on the next line"
    );
}

#[test]
fn a_bare_builtin_call_never_binds_to_a_method() {
    let snapshot = go_snapshot();
    let pick = go_node(&snapshot, "app/helper.go", "pick");
    let max = go_node(&snapshot, "app/helper.go", "max");
    assert_eq!(go_calls(&snapshot, &pick, &max), 0);
}

#[test]
fn versioned_import_paths_name_their_package() {
    let fixture = Fixture::new();
    fixture.write("go.mod", "module example.com/svc\n\ngo 1.22\n");
    fixture.write(
        "config/config.go",
        "package config

import (
\t\"math/rand/v2\"

\t\"gopkg.in/yaml.v3\"
\t\"github.com/mattn/go-sqlite3\"
)

type Deck struct{}

func (d *Deck) Shuffle(n int, swap func(i, j int)) {}

type Cfg struct{}

func (c *Cfg) Unmarshal(b []byte, v any) error { return nil }

func (c *Cfg) Version() string { return \"\" }

func Load(b []byte) (*Cfg, error) {
\tvar c Cfg
\tif err := yaml.Unmarshal(b, &c); err != nil {
\t\treturn nil, err
\t}
\trand.Shuffle(3, func(i, j int) {})
\t_ = sqlite3.Version()
\treturn &c, nil
}
",
    );
    let snapshot = Analyzer::default().analyze(&fixture.root).unwrap();
    for method in ["Shuffle", "Unmarshal", "Version"] {
        let target = go_node(&snapshot, "config/config.go", method);
        assert_eq!(
            incoming_calls(&snapshot, &target),
            0,
            "{method}: math/rand/v2 is rand, gopkg.in/yaml.v3 is yaml, go-sqlite3 is sqlite3"
        );
    }
}
