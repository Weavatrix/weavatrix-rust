//! Module trees under every Cargo target root, associated functions that
//! belong to the resolved type, and glob cycles walked once per name.

use crate::module_paths::{analyze, edges, symbol};
use std::fmt::Write as _;
use std::time::{Duration, Instant};
use weavatrix_rust::EdgeKind;

#[test]
fn cargo_target_roots_own_their_module_directory() {
    let snapshot = analyze(&[
        (
            "Cargo.toml",
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        ("src/lib.rs", "pub fn lib_fn() {}\n"),
        (
            "tests/it.rs",
            "mod common;\n\nuse common::helper;\nuse common::Fix;\n\n#[test]\nfn t() {\n    helper();\n    common::helper();\n    let _f: Fix = Fix::new();\n    demo::lib_fn();\n}\n",
        ),
        (
            "tests/common/mod.rs",
            "pub fn helper() {}\n\npub struct Fix;\n\nimpl Fix {\n    pub fn new() -> Self {\n        Fix\n    }\n}\n",
        ),
        (
            "src/bin/tool.rs",
            "mod helper;\n\nuse helper::{assist, Config};\n\nfn main() {\n    assist();\n    let _c: Config = Config::default();\n}\n",
        ),
        (
            "src/bin/helper.rs",
            "pub fn assist() {}\n\n#[derive(Default)]\npub struct Config;\n",
        ),
        (
            "benches/b.rs",
            "mod support;\nuse support::prepare;\n\nfn bench() {\n    prepare();\n    support::prepare();\n}\n",
        ),
        ("benches/support.rs", "pub fn prepare() {}\n"),
    ]);
    let t = symbol(&snapshot, "tests/it.rs", "t");
    let helper = symbol(&snapshot, "tests/common/mod.rs", "helper");
    let fix = symbol(&snapshot, "tests/common/mod.rs", "Fix");
    let new = symbol(&snapshot, "tests/common/mod.rs", "new");
    let lib_fn = symbol(&snapshot, "src/lib.rs", "lib_fn");
    assert_eq!(
        edges(&snapshot, &EdgeKind::Calls, &t, &helper).len(),
        2,
        "helper() and common::helper(): `mod common;` in tests/it.rs is tests/common/mod.rs"
    );
    assert_eq!(edges(&snapshot, &EdgeKind::Calls, &t, &new).len(), 1);
    assert_eq!(edges(&snapshot, &EdgeKind::References, &t, &fix).len(), 2);
    assert_eq!(edges(&snapshot, &EdgeKind::Calls, &t, &lib_fn).len(), 1);

    let main = symbol(&snapshot, "src/bin/tool.rs", "main");
    let assist = symbol(&snapshot, "src/bin/helper.rs", "assist");
    let config = symbol(&snapshot, "src/bin/helper.rs", "Config");
    assert_eq!(edges(&snapshot, &EdgeKind::Calls, &main, &assist).len(), 1);
    assert_eq!(
        edges(&snapshot, &EdgeKind::References, &main, &config).len(),
        2
    );

    let bench = symbol(&snapshot, "benches/b.rs", "bench");
    let prepare = symbol(&snapshot, "benches/support.rs", "prepare");
    assert_eq!(
        edges(&snapshot, &EdgeKind::Calls, &bench, &prepare).len(),
        2
    );
}

#[test]
fn an_associated_function_belongs_to_the_type_the_path_names() {
    let snapshot = analyze(&[
        ("src/lib.rs", "mod a;\nmod b;\nmod user;\n"),
        (
            "src/a.rs",
            "#[derive(Default)]\npub struct Store;\n\npub struct Wrapper<T>(pub T);\n\nimpl<T> Wrapper<T> {\n    pub fn wrap(value: T) -> Self {\n        Wrapper(value)\n    }\n}\n",
        ),
        (
            "src/b.rs",
            "pub struct Store;\n\nimpl Default for Store {\n    fn default() -> Self {\n        Store\n    }\n}\n\nimpl Store {\n    pub fn open() -> Self {\n        Store\n    }\n}\n",
        ),
        (
            "src/user.rs",
            "use crate::a::{Store, Wrapper};\n\npub fn make() {\n    let _s = Store::default();\n    let _o = Store::open();\n    let _w = Wrapper::wrap(1);\n}\n",
        ),
    ]);
    let make = symbol(&snapshot, "src/user.rs", "make");
    let wrap = symbol(&snapshot, "src/a.rs", "wrap");
    assert_eq!(edges(&snapshot, &EdgeKind::Calls, &make, &wrap).len(), 1);
    for other in ["default", "open"] {
        let method = symbol(&snapshot, "src/b.rs", other);
        assert!(
            edges(&snapshot, &EdgeKind::Calls, &make, &method).is_empty(),
            "a::Store::{other} is not b::Store::{other}: the derive is a::Store's, the impl is b::Store's"
        );
    }
}

/// A prelude module glob-re-exports every module, and every module glob-imports
/// the prelude: each lookup crosses the cycle. A walk that follows every path
/// instead of every module once took 20 seconds here in a debug build; the
/// memoized walk takes about a tenth of a second.
#[test]
fn glob_cycles_are_walked_once_per_name() {
    const MODULES: usize = 12;
    let mut lib = String::from("mod prelude;\n");
    let mut prelude = String::new();
    let mut modules = Vec::new();
    for k in 0..MODULES {
        let next = (k + 1) % MODULES;
        writeln!(lib, "mod m{k};").unwrap();
        writeln!(prelude, "pub use crate::m{k}::*;").unwrap();
        let mut body = format!(
            "use crate::prelude::*;\n\npub struct T{k};\n\npub fn f{k}(_: T{next}) -> Option<Vec<String>> {{\n    f{next}(T{k});\n"
        );
        for line in 0..40 {
            writeln!(
                body,
                "    let _v{line}: Result<Vec<String>, String> = Ok(Vec::new());"
            )
            .unwrap();
        }
        body.push_str("    Some(Vec::new())\n}\n");
        modules.push((format!("src/m{k}.rs"), body));
    }
    let mut files = vec![
        ("src/lib.rs", lib.as_str()),
        ("src/prelude.rs", prelude.as_str()),
    ];
    files.extend(
        modules
            .iter()
            .map(|(path, body)| (path.as_str(), body.as_str())),
    );
    let started = Instant::now();
    let snapshot = analyze(&files);
    let elapsed = started.elapsed();
    for k in 0..MODULES {
        let next = (k + 1) % MODULES;
        let file = format!("src/m{k}.rs");
        let caller = symbol(&snapshot, &file, &format!("f{k}"));
        let target = symbol(&snapshot, &format!("src/m{next}.rs"), &format!("f{next}"));
        assert_eq!(
            edges(&snapshot, &EdgeKind::Calls, &caller, &target).len(),
            1,
            "f{k} calls f{next} through the prelude glob"
        );
        let parameter = symbol(&snapshot, &format!("src/m{next}.rs"), &format!("T{next}"));
        assert_eq!(
            edges(&snapshot, &EdgeKind::References, &caller, &parameter).len(),
            1,
            "the T{next} parameter type through the prelude glob"
        );
    }
    assert!(
        elapsed < Duration::from_secs(10),
        "glob cycles took {elapsed:?}"
    );
}
