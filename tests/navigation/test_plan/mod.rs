#![cfg(feature = "git")]

mod dispatch;

use crate::{language_fixture::Fixture, support::GitFixture};
use blazingly_json::json;
use weavatrix_rust::{Weavatrix, tools};

#[test]
fn revision_plan_uses_symbol_calls_and_verified_change_reuses_the_plan() {
    let fixture = GitFixture::new();
    let library = "export function updated() { return 1; }\n\
                   export function uncovered() { return 1; }\n\
                   export function spare() { return 3; }\n";
    fixture.write("src/library.js", library);
    fixture.write(
        "tests/direct.test.js",
        "import { updated } from '../src/library.js';\ntest('direct', () => updated());\n",
    );
    let unrelated =
        "import { spare } from '../src/library.js';\ntest('unrelated', () => spare());\n";
    fixture.write("tests/file-only.test.js", unrelated);
    fixture.commit("base");
    fixture.write("src/library.js", &library.replace("return 1", "return 2"));
    fixture.write("tests/changed.e2e.js", "test('changed', () => 2);\n");
    fixture.commit("candidate");
    fixture.write("tests/direct.test.js", unrelated);
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let plan = tools::call(
        &mut engine,
        "select_tests",
        json!({
            "base_ref": "HEAD~1", "head_ref": "HEAD", "detail": "plan"
        }),
    )
    .unwrap();
    assert_eq!(plan["tests"][0]["path"], "tests/changed.e2e.js", "{plan}");
    assert_eq!(plan["tests"][1]["path"], "tests/direct.test.js", "{plan}");
    assert_eq!(plan["tests"][1]["change"]["symbol"], "updated", "{plan}");
    assert_eq!(plan["tests"].as_array().unwrap().len(), 2, "{plan}");
    assert_eq!(
        plan["unconfirmed_symbols"][0]["symbol"], "uncovered",
        "{plan}"
    );

    let verified = tools::call(&mut engine, "verified_change", json!({
        "base_ref": "HEAD~1", "head_ref": "HEAD", "task": "Verify changes", "max_impact_nodes": 1
    })).unwrap();
    for key in ["tests", "unconfirmed_symbols", "candidate"] {
        assert_eq!(verified["tests"]["selection"][key], plan[key], "{verified}");
    }
    assert_eq!(
        verified["tests"]["execution"]["present"], false,
        "{verified}"
    );
}

#[test]
fn plan_recognizes_symbol_calls_from_multiple_test_runners() {
    for (source, definition, suite, test) in [
        (
            "app/value.py",
            "def calculate():\n    return 1\n",
            "tests/test_value.py",
            "from app.value import calculate\n\ndef test_value():\n    assert calculate() == 1\n",
        ),
        (
            "Sources/Value/Value.swift",
            "func calculate() -> Int { return 1 }\n",
            "Tests/ValueTests/ValueTests.swift",
            "func testValue() { _ = calculate() }\n",
        ),
        (
            "include/value.hpp",
            "inline int calculate() { return 1; }\n",
            "tests/value_test.cpp",
            "#include \"../include/value.hpp\"\nint test_value() { return calculate(); }\n",
        ),
        (
            "src/lib.rs",
            "pub fn calculate() -> i32 { 1 }\n#[test]\nfn checks_calculate() { assert_eq!(calculate(), 1); }\n",
            "src/lib.rs",
            "",
        ),
    ] {
        let fixture = Fixture::new();
        if std::path::Path::new(source)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("swift"))
        {
            fixture.write("Package.swift", "// swift-tools-version:5.9\n");
        }
        fixture.write(source, definition);
        if source != suite {
            fixture.write(suite, test);
        }
        let mut engine = Weavatrix::open(&fixture.root).unwrap();
        let plan = tools::call(
            &mut engine,
            "select_tests",
            json!({"files": [source], "detail": "plan"}),
        )
        .unwrap();
        assert_eq!(plan["tests"][0]["path"], suite, "{plan}");
        assert_eq!(plan["tests"][0]["reason"], "symbol_call_path", "{plan}");
        assert_eq!(plan["tests"][0]["change"]["symbol"], "calculate", "{plan}");
    }
}
