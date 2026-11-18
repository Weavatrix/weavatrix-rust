use crate::support::GitFixture;
use blazingly_json::{Value, json};
use weavatrix_rust::{Weavatrix, tools};

#[test]
fn uses_edges_not_declared_style_or_folder_names_alone() {
    let fixture = GitFixture::new();
    fixture.write("src/domain/index.js", "export const model = 1;\n");
    fixture.write("src/application/index.js", "export const useCase = 1;\n");
    fixture.write("src/infra/index.js", "export const store = 1;\n");
    fixture.write(".weavatrix/architecture.json", r#"{"style":"onion"}"#);
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let empty = tools::call(&mut engine, "architecture_inventory", json!({})).unwrap();
    assert_eq!(
        hypothesis(&empty, "onion")["status"],
        "INSUFFICIENT_EVIDENCE"
    );
    assert_eq!(
        hypothesis(&empty, "modular_source")["status"],
        "INSUFFICIENT_EVIDENCE"
    );

    fixture.write(
        "src/application/index.js",
        "import { model } from '../domain/index.js';\nexport const useCase = model;\n",
    );
    fixture.write(
        "src/infra/index.js",
        "import { useCase } from '../application/index.js';\nexport const store = useCase;\n",
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let summary = tools::call(&mut engine, "architecture_inventory", json!({})).unwrap();
    let full = tools::call(
        &mut engine,
        "architecture_inventory",
        json!({"detail":"full", "max_results":1}),
    )
    .unwrap();
    assert_eq!(
        hypothesis(&summary, "modular_source")["status"],
        "SUPPORTED"
    );
    assert_eq!(hypothesis(&summary, "onion")["status"], "CANDIDATE");
    assert_eq!(
        summary["architecture_hypotheses"],
        full["architecture_hypotheses"]
    );
}

#[test]
fn outward_core_dependency_contradicts_onion_candidate() {
    let fixture = GitFixture::new();
    fixture.write(
        "src/domain/index.js",
        "import { store } from '../infra/index.js';\nexport const model = store;\n",
    );
    fixture.write(
        "src/application/index.js",
        "import { model } from '../domain/index.js';\nexport const useCase = model;\n",
    );
    fixture.write(
        "src/infra/index.js",
        "import { useCase } from '../application/index.js';\nexport const store = useCase;\n",
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(&mut engine, "architecture_inventory", json!({})).unwrap();
    let onion = hypothesis(&report, "onion");
    assert_eq!(onion["status"], "CONTRADICTED", "{report}");
    assert_eq!(
        onion["contradictions"][0]["signal"],
        "core_depends_on_outer"
    );
}

#[test]
fn ports_and_adapters_need_coupling_not_just_named_folders() {
    let fixture = GitFixture::new();
    fixture.write("src/ports/index.js", "export const port = 1;\n");
    fixture.write("src/adapters/index.js", "export const adapter = 1;\n");
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let empty = tools::call(&mut engine, "architecture_inventory", json!({})).unwrap();
    assert_eq!(
        hypothesis(&empty, "ports_and_adapters")["status"],
        "INSUFFICIENT_EVIDENCE"
    );
    fixture.write(
        "src/adapters/index.js",
        "import { port } from '../ports/index.js';\nexport const adapter = port;\n",
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let linked = tools::call(&mut engine, "architecture_inventory", json!({})).unwrap();
    assert_eq!(
        hypothesis(&linked, "ports_and_adapters")["status"],
        "CANDIDATE"
    );
}

#[test]
fn unresolved_cross_file_implementation_stays_candidate() {
    let fixture = GitFixture::new();
    fixture.write(
        "src/ports/repository.ts",
        "export interface Repository { load(): string; }\n",
    );
    fixture.write("src/adapters/memory.ts", "import type { Repository } from '../ports/repository';\nexport class MemoryRepository implements Repository { load(): string { return 'ok'; } }\n");
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(&mut engine, "architecture_inventory", json!({})).unwrap();
    let ports = hypothesis(&report, "ports_and_adapters");
    assert_eq!(ports["status"], "CANDIDATE", "{report}");
    assert!(ports["unknowns"].as_array().unwrap().iter().any(|item| {
        item.as_str()
            .unwrap()
            .contains("implementation was not resolved")
    }));
}

#[test]
#[cfg(feature = "lang-rust")]
fn rust_trait_implementation_supports_onion_inward_dependencies() {
    let fixture = GitFixture::new();
    fixture.write(
        "src/lib.rs",
        "pub mod domain; pub mod application; pub mod infra;\n",
    );
    fixture.write(
        "src/domain/mod.rs",
        "pub trait Repository { fn load(&self) -> u32; }\n",
    );
    fixture.write("src/application/mod.rs", "use crate::domain::Repository;\npub fn run(repository: &dyn Repository) -> u32 { repository.load() }\n");
    fixture.write("src/infra/mod.rs", "use crate::application::run;\nuse crate::domain::Repository;\npub struct Memory;\nimpl Repository for Memory { fn load(&self) -> u32 { 1 } }\npub fn execute() -> u32 { run(&Memory) }\n");
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(&mut engine, "architecture_inventory", json!({})).unwrap();
    let onion = hypothesis(&report, "onion");
    assert_eq!(onion["status"], "SUPPORTED", "{report}");
    assert!(
        !onion["observed_signals"][6]["evidence"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
#[cfg(feature = "lang-rust")]
fn rust_port_implementation_supports_ports_and_adapters() {
    let fixture = GitFixture::new();
    fixture.write("src/lib.rs", "pub mod ports; pub mod adapters;\n");
    fixture.write(
        "src/ports/mod.rs",
        "pub trait Repository { fn load(&self) -> u32; }\n",
    );
    fixture.write("src/adapters/mod.rs", "use crate::ports::Repository;\npub struct Memory;\nimpl Repository for Memory { fn load(&self) -> u32 { 1 } }\n");
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(&mut engine, "architecture_inventory", json!({})).unwrap();
    let ports = hypothesis(&report, "ports_and_adapters");
    assert_eq!(ports["status"], "SUPPORTED", "{report}");
    assert!(
        !ports["observed_signals"][4]["evidence"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
#[cfg(feature = "lang-rust")]
fn inherent_rust_impl_does_not_invent_a_port_implementation() {
    let fixture = GitFixture::new();
    fixture.write("src/lib.rs", "pub mod ports; pub mod adapters;\n");
    fixture.write(
        "src/ports/mod.rs",
        "pub trait Repository { fn load(&self) -> u32; }\n",
    );
    fixture.write("src/adapters/mod.rs", "use crate::ports::Repository;\npub struct Memory;\nimpl Memory { pub fn load(&self) -> u32 { 1 } }\n");
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(&mut engine, "architecture_inventory", json!({})).unwrap();
    assert_eq!(
        hypothesis(&report, "ports_and_adapters")["status"],
        "CANDIDATE"
    );
}

#[test]
fn detection_names_the_ranked_style_and_ignores_the_declared_contract() {
    let fixture = GitFixture::new();
    fixture.write(
        ".weavatrix/architecture.json",
        r#"{"style":"microservices"}"#,
    );
    fixture.write("src/domain/index.js", "export const model = 1;\n");
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let early = tools::call(&mut engine, "architecture_inventory", json!({})).unwrap();
    let detection = &early["architecture_hypotheses"]["detection"];
    assert!(detection["architecture"]["name"].is_null(), "{early}");
    assert_eq!(detection["architecture"]["status"], "INSUFFICIENT_EVIDENCE");
    assert_eq!(detection["health"]["status"], "INSUFFICIENT_EVIDENCE");
    assert_eq!(detection["rule_table"], "weavatrix.architecture-rules.v1");
    assert!(detection["patterns"].as_array().unwrap().is_empty());
    fixture.write(
        "src/application/index.js",
        "import { model } from '../domain/index.js';\nexport const useCase = model;\n",
    );
    fixture.write(
        "src/infra/index.js",
        "import { useCase } from '../application/index.js';\nexport const store = useCase;\n",
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(&mut engine, "architecture_inventory", json!({})).unwrap();
    let detection = &report["architecture_hypotheses"]["detection"];
    assert_eq!(detection["architecture"]["name"], "onion", "{report}");
    assert_eq!(detection["architecture"]["status"], "CANDIDATE");
    assert_eq!(
        detection["architecture"]["organization"]["name"],
        "modular_source"
    );
    assert_eq!(
        detection["architecture"]["organization"]["status"],
        "SUPPORTED"
    );
    assert_eq!(
        report["architecture_hypotheses"]["hypotheses"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
}

#[test]
fn detection_pattern_cues_name_repository_and_mvc() {
    let fixture = GitFixture::new();
    fixture.write("src/models/index.js", "export const model = 1;\n");
    fixture.write("src/views/index.js", "export const view = 1;\n");
    fixture.write("src/controllers/index.js", "export const controller = 1;\n");
    fixture.write(
        "src/ports/repository.ts",
        "export interface OrderRepository { load(): string; }\n",
    );
    fixture.write("src/commands/index.ts", "export const command = 1;\n");
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(&mut engine, "architecture_inventory", json!({})).unwrap();
    let patterns = report["architecture_hypotheses"]["detection"]["patterns"]
        .as_array()
        .unwrap();
    let mvc = patterns.iter().find(|item| item["name"] == "mvc").unwrap();
    let repository = patterns
        .iter()
        .find(|item| item["name"] == "repository")
        .unwrap();
    assert_eq!(mvc["status"], "CANDIDATE", "{report}");
    let detection = &report["architecture_hypotheses"]["detection"];
    assert_eq!(detection["architecture"]["name"], "mvc", "{report}");
    assert_eq!(detection["health"]["status"], "CANDIDATE", "{report}");
    assert_eq!(repository["status"], "CANDIDATE", "{report}");
    assert!(
        repository["evidence"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| { item["cue"] == "segment" && item["match"] == "repository" })
    );
    assert!(patterns.iter().all(|item| item["name"] != "cqrs"));
}

#[test]
#[cfg(feature = "lang-rust")]
fn detection_implemented_repository_trait_is_supported() {
    let fixture = GitFixture::new();
    fixture.write("src/lib.rs", "pub mod ports; pub mod adapters;\n");
    fixture.write(
        "src/ports/mod.rs",
        "pub trait Repository { fn load(&self) -> u32; }\n",
    );
    fixture.write(
        "src/adapters/mod.rs",
        "use crate::ports::Repository;\npub struct Memory;\nimpl Repository for Memory { fn load(&self) -> u32 { 1 } }\n",
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(&mut engine, "architecture_inventory", json!({})).unwrap();
    let patterns = report["architecture_hypotheses"]["detection"]["patterns"]
        .as_array()
        .unwrap();
    let repository = patterns
        .iter()
        .find(|item| item["name"] == "repository")
        .unwrap_or_else(|| panic!("{report}"));
    assert_eq!(repository["status"], "SUPPORTED", "{report}");
}

fn hypothesis<'report>(report: &'report Value, name: &str) -> &'report Value {
    report["architecture_hypotheses"]["hypotheses"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["name"] == name)
        .unwrap()
}
