//! What a verification looks at: a barrel does not fan an import out to every
//! module it forwards, files the scan policy keeps out of a component are
//! named rather than skipped in silence, and a contract saved with a UTF-8
//! BOM is read.

use crate::contract_fixture::verify;
use crate::support::GitFixture;
use blazingly_json::{Value, json};

fn write(fixture: &GitFixture, contract: &Value) {
    fixture.write(
        ".weavatrix/architecture.json",
        &blazingly_json::to_string_pretty(contract).unwrap(),
    );
}

fn forbid(id: &str, from: &str, to: &str) -> Value {
    json!({"id": id, "action": "forbid", "from": [from], "to": [to],
           "kinds": ["imports", "calls", "re_exports", "references", "depends_on"]})
}

fn components(ids: &[(&str, &str)]) -> Value {
    json!(
        ids.iter()
            .map(|(id, path)| json!({"id": id, "paths": [path]}))
            .collect::<Vec<_>>()
    )
}

#[test]
fn a_javascript_barrel_does_not_fan_an_import_out_to_unrelated_modules() {
    let fixture = GitFixture::new();
    fixture.write("shared/a.js", "export function a() { return 1; }\n");
    fixture.write("core/b.js", "export function b() { return 2; }\n");
    fixture.write(
        "shared/index.js",
        "export { a } from './a.js';\nexport { b } from '../core/b.js';\n",
    );
    fixture.write(
        "web/page.js",
        "import { a } from '../shared/index.js';\nexport function page() { return a(); }\n",
    );
    let contract = json!({
        "components": components(&[("web", "web"), ("core", "core"), ("shared", "shared")]),
        "dependencyRules": [forbid("web-not-core", "web", "core")]
    });
    write(&fixture, &contract);
    let report = verify(&fixture);
    assert_eq!(report["state"], "PASS", "{report}");
    assert_eq!(report["new"], json!([]), "{report}");

    // Importing the name the barrel forwards from core is a real dependency.
    fixture.write(
        "web/page.js",
        "import { b } from '../shared/index.js';\nexport function page() { return b(); }\n",
    );
    let report = verify(&fixture);
    assert_eq!(report["state"], "BLOCKED", "{report}");
    assert!(
        report["new"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["target"]["id"] == "file:core/b.js"),
        "{report}"
    );
}

#[test]
fn a_rust_crate_root_reexport_does_not_couple_an_unrelated_module() {
    let fixture = GitFixture::new();
    fixture.write(
        "Cargo.toml",
        "[package]\nname = \"fx\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    fixture.write(
        "src/lib.rs",
        "pub mod engine;\npub mod ops;\npub mod lang;\npub use engine::Engine;\npub use ops::Op;\n",
    );
    fixture.write(
        "src/engine/mod.rs",
        "pub struct Engine;\nimpl Engine { pub fn run(&self) -> u32 { 1 } }\n",
    );
    fixture.write(
        "src/ops/mod.rs",
        "pub struct Op;\nimpl Op { pub fn go(&self) -> u32 { 2 } }\n",
    );
    fixture.write(
        "src/lang/mod.rs",
        "use crate::Engine;\npub fn parse() -> u32 { Engine.run() }\n",
    );
    let contract = json!({
        "components": components(&[
            ("engine", "src/engine"), ("ops", "src/ops"), ("lang", "src/lang"), ("facade", "src/lib.rs")
        ]),
        "dependencyRules": [forbid("lang-not-ops", "lang", "ops")]
    });
    write(&fixture, &contract);
    let report = verify(&fixture);
    assert_eq!(report["state"], "PASS", "{report}");
    assert_eq!(report["new"], json!([]), "{report}");
}

#[test]
fn files_the_scan_policy_excludes_inside_a_component_are_named() {
    let fixture = GitFixture::new();
    fixture.write(
        "api/orders.js",
        "export function getOrder(id) { return id; }\n",
    );
    fixture.write("core/repo.js", "export const repo = 1;\n");
    fixture.write(
        "core/vendor/v.js",
        "import { getOrder } from '../../api/orders.js';\nexport const v = () => getOrder(3);\n",
    );
    let contract = json!({
        "components": components(&[("api", "api"), ("core", "core")]),
        "dependencyRules": [forbid("core-not-api", "core", "api")]
    });
    write(&fixture, &contract);
    let report = verify(&fixture);
    let diagnostic = report["contract_diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["code"] == "component_files_not_scanned")
        .unwrap_or_else(|| panic!("the excluded vendor/ must be named: {report}"));
    assert_eq!(diagnostic["path"], "core/vendor", "{report}");
    assert_eq!(diagnostic["components"], json!(["core"]), "{report}");
    assert_eq!(diagnostic["reason"], "package_store", "{report}");
    assert_eq!(diagnostic["severity"], "warn", "{report}");
}

#[test]
fn a_contract_saved_with_a_utf8_bom_is_read() {
    let fixture = GitFixture::new();
    fixture.write("src/lib.rs", "pub fn answer() -> u32 { 42 }\n");
    fixture.write(
        ".weavatrix/architecture.json",
        "\u{feff}{\"components\":[{\"id\":\"src\",\"paths\":[\"src\"]}],\"dependencyRules\":[]}",
    );
    let report = verify(&fixture);
    assert_eq!(report["state"], "PASS", "{report}");
    assert_eq!(report["enforceable"], true, "{report}");
}
