use super::{call, call_err, empty_args, strings};
use crate::language_fixture::Fixture;
use blazingly_json::{Value, json};

fn member<'a>(report: &'a Value, ecosystem: &str) -> &'a Value {
    &report["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|workspace| workspace["ecosystem"] == ecosystem)
        .unwrap_or_else(|| panic!("no {ecosystem} workspace: {report}"))["members"][0]
}

fn resolution<'a>(member: &'a Value, name: &str) -> &'a Value {
    &member["dependencies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|dependency| dependency["name"] == name)
        .unwrap_or_else(|| panic!("no dependency {name}: {member}"))["resolution"]
}

/// api-build-ci-16: a registry range is an external declaration, not an
/// unresolved one, so a plain npm package is not permanently INCOMPLETE.
#[test]
fn npm_registry_ranges_are_external_declarations_and_local_specs_stay_unresolved() {
    let fixture = Fixture::new();
    fixture.write(
        "package.json",
        r#"{"name":"svc","dependencies":{"express":"^4.19.0","left-pad":"latest"},"devDependencies":{"jest":"29.7.0"}}"#,
    );
    fixture.write("index.js", "export const value = 1;\n");
    let report = call(&fixture, "build_graph", empty_args());
    let npm = member(&report, "npm");
    for name in ["express", "left-pad", "jest"] {
        assert_eq!(resolution(npm, name), "EXTERNAL_DECLARATION", "{report}");
    }
    assert_eq!(report["analysis"]["unknowns_total"], 0, "{report}");
    assert_eq!(report["status"], "COMPLETE", "{report}");
    let model = report["model"].as_str().unwrap();
    assert!(model.contains("no lockfile"), "{model}");

    let local = Fixture::new();
    local.write(
        "package.json",
        r#"{"name":"svc","dependencies":{"shared":"file:../shared"}}"#,
    );
    local.write("index.js", "export const value = 1;\n");
    let report = call(&local, "build_graph", empty_args());
    assert_eq!(
        resolution(member(&report, "npm"), "shared"),
        "LOCAL_PATH_UNRESOLVED",
        "{report}"
    );
    assert_eq!(report["status"], "INCOMPLETE", "{report}");
}

/// api-build-ci-17: build.rs is Cargo's custom-build target.
#[test]
fn cargo_build_script_is_a_custom_build_target_unless_disabled() {
    let fixture = Fixture::new();
    fixture.write(
        "Cargo.toml",
        "[package]\nname = 'demo'\nversion = '0.1.0'\n\n[build-dependencies]\ncc = '1'\n",
    );
    fixture.write("build.rs", "fn main() {}\n");
    fixture.write("src/main.rs", "fn main() {}\n");
    let report = call(&fixture, "build_graph", empty_args());
    let targets = member(&report, "cargo")["targets"].as_array().unwrap();
    let script = targets
        .iter()
        .find(|target| target["kind"] == "custom-build")
        .unwrap_or_else(|| panic!("no custom-build target: {report}"));
    assert_eq!(script["path"], "build.rs");

    let disabled = Fixture::new();
    disabled.write(
        "Cargo.toml",
        "[package]\nname = 'demo'\nversion = '0.1.0'\nbuild = false\n",
    );
    disabled.write("build.rs", "fn main() {}\n");
    disabled.write("src/main.rs", "fn main() {}\n");
    let report = call(&disabled, "build_graph", empty_args());
    let kinds = member(&report, "cargo")["targets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|target| target["kind"].clone())
        .collect::<Vec<_>>();
    assert!(!kinds.contains(&json!("custom-build")), "{report}");
}

/// api-build-ci-17: an out-of-range `max_members` is an error, and the applied
/// cap is echoed.
#[test]
fn build_graph_rejects_out_of_range_member_caps_and_echoes_the_cap() {
    let fixture = Fixture::new();
    fixture.write("package.json", r#"{"name":"svc"}"#);
    fixture.write("index.js", "export const value = 1;\n");
    for bad in [0, 2001] {
        let error = call_err(&fixture, "build_graph", json!({"max_members": bad}));
        assert!(error.contains("max_members"), "{error}");
    }
    let report = call(&fixture, "build_graph", json!({"max_members": 7}));
    assert_eq!(report["max_members"], 7, "{report}");
    let report = call(&fixture, "build_graph", empty_args());
    assert_eq!(report["max_members"], 500, "{report}");
    assert!(strings(&report["manifest_diagnostics"]).is_empty());
}
