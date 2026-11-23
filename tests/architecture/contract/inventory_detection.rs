//! architecture-4, -5, -6, -14, -23: detection labels drawn from evidence,
//! not from one file name, a file extension or a data folder.

use crate::support::GitFixture;
use blazingly_json::{Value, json};
use weavatrix_rust::{Weavatrix, tools};

fn inventory(fixture: &GitFixture, args: Value) -> Value {
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    tools::call(&mut engine, "architecture_inventory", args).unwrap()
}

fn detection(report: &Value) -> &Value {
    &report["architecture_hypotheses"]["detection"]
}

#[test]
fn one_file_named_plugin_does_not_name_the_repository_style() {
    let stem = GitFixture::new();
    stem.write("src/ingest/plugin.js", "export const decode = 1;\n");
    stem.write("src/core/run.js", "export const run = 2;\n");
    let report = inventory(&stem, json!({}));
    let patterns = detection(&report)["patterns"].as_array().unwrap();
    assert!(
        patterns.iter().any(|row| row["name"] == "plugin"),
        "the file still nominates the pattern row: {report}"
    );
    assert_ne!(
        detection(&report)["architecture"]["name"],
        "plugin",
        "{report}"
    );
    assert_ne!(detection(&report)["health"]["style"], "plugin", "{report}");

    let directory = GitFixture::new();
    directory.write("src/plugins/alpha.js", "export const alpha = 1;\n");
    directory.write("src/plugins/beta.js", "export const beta = 2;\n");
    let report = inventory(&directory, json!({}));
    assert_eq!(
        detection(&report)["architecture"]["name"],
        "plugin",
        "{report}"
    );
}

#[test]
fn yaml_is_kubernetes_only_when_it_declares_a_resource() {
    let plain = GitFixture::new();
    plain.write(
        "config/settings.yml",
        "name: settings\nsteps:\n  - run: build\n",
    );
    plain.write("src/app.js", "export const app = 1;\n");
    let report = inventory(&plain, json!({}));
    let languages = detection(&report)["languages"].clone();
    assert!(!languages.to_string().contains("kubernetes"), "{report}");
    assert!(languages.to_string().contains("yaml"), "{report}");

    let manifest = GitFixture::new();
    manifest.write(
        "ops/deployment.yaml",
        "apiVersion: apps/v1\nkind: Deployment\nmetadata:\n  name: api\n",
    );
    manifest.write("src/app.js", "export const app = 1;\n");
    let report = inventory(&manifest, json!({}));
    assert!(
        detection(&report)["languages"]
            .to_string()
            .contains("kubernetes"),
        "{report}"
    );
}

#[test]
fn smells_and_roles_come_from_code_not_from_data_files() {
    let fixture = GitFixture::new();
    let rows = (0..400).fold(String::new(), |mut rows, index| {
        rows.push_str("  ");
        rows.push_str(&index.to_string());
        rows.push(',');
        rows
    });
    fixture.write("data/big.json", &format!("[\n{rows}\n  0\n]\n"));
    fixture.write("src/big.js", &"export const line = 1;\n".repeat(320));
    fixture.write("src/rows.py", "def export_rows():\n    return 1\n");
    fixture.write(
        "initialData/models/device.json",
        "{\"model\": \"NCS540\"}\n",
    );
    fixture.write("initialData/interfaces/cisco.json", "{\"port\": 1}\n");
    let report = inventory(&fixture, json!({"response_detail": "full"}));
    let smells = &detection(&report)["health"]["smells"];
    let oversized = smells
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "oversized")
        .unwrap_or_else(|| panic!("{report}"));
    assert_eq!(oversized["paths"], json!(["src/big.js"]), "{report}");
    assert!(
        smells
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["name"] != "named_export"),
        "{report}"
    );
    let hypotheses = report["architecture_hypotheses"]["hypotheses"].to_string();
    assert!(!hypotheses.contains("initialData/models"), "{hypotheses}");
    assert!(
        !hypotheses.contains("initialData/interfaces"),
        "{hypotheses}"
    );
}

#[test]
fn the_starter_root_component_holds_code_only() {
    let fixture = GitFixture::new();
    fixture.write("index.js", "export const boot = 1;\n");
    fixture.write("knip.json", "{}\n");
    fixture.write(".depcheckrc.yaml", "ignores: []\n");
    fixture.write(
        "docker-compose.local.yml",
        "services:\n  api:\n    image: api\n",
    );
    fixture.write("src/app.js", "export const app = 1;\n");
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(&mut engine, "get_architecture_contract", json!({})).unwrap();
    let root = report["starter"]["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|component| component["id"] == "root")
        .unwrap_or_else(|| panic!("{report}"));
    assert_eq!(root["paths"], json!(["index.js"]), "{report}");
}
