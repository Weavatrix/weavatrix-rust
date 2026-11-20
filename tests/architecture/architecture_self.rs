#[cfg(feature = "lang-rust")]
use crate::support::GitFixture;
use blazingly_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use weavatrix_rust::{Weavatrix, operations};

const MAX_FILE_LINES: usize = 300;

#[test]
fn repository_satisfies_its_own_architecture_contract() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut engine = Weavatrix::open(root).expect("open the package repository");
    let report = operations::call(&mut engine, "verify_architecture", json!({}))
        .expect("evaluate the architecture contract");

    assert_eq!(
        report["state"],
        Value::String("PASS".into()),
        "architecture report:\n{}",
        blazingly_json::to_string_pretty(&report).unwrap()
    );
    assert_eq!(report["enforceable"], true);
}

#[test]
fn production_and_verification_files_stay_within_the_budget() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut oversized = Vec::new();
    for relative in ["src", "tests", "benches", "scripts"] {
        collect_files(&root.join(relative), &mut |path| {
            if !matches!(
                path.extension().and_then(|extension| extension.to_str()),
                Some("rs" | "js" | "mjs" | "ts" | "tsx")
            ) {
                return;
            }
            let source = fs::read_to_string(path).expect("read governed source");
            let lines = physical_lines(&source);
            if lines > MAX_FILE_LINES {
                oversized.push(format!(
                    "{} has {lines} lines",
                    path.strip_prefix(root).unwrap().display()
                ));
            }
        });
    }
    assert!(oversized.is_empty(), "{}", oversized.join("\n"));
}

#[test]
fn rust_directories_stay_at_ten_source_files() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut crowded = Vec::new();
    for relative in ["src", "tests"] {
        collect_directories(&root.join(relative), &mut |directory| {
            let files = std::fs::read_dir(directory)
                .unwrap()
                .filter_map(std::result::Result::ok)
                .filter(|entry| entry.path().extension().and_then(|ext| ext.to_str()) == Some("rs"))
                .count();
            if files > 10 {
                crowded.push(format!(
                    "{} has {files} .rs files",
                    directory.strip_prefix(root).unwrap().display()
                ));
            }
        });
    }
    assert!(crowded.is_empty(), "{}", crowded.join("\n"));
}

#[test]
fn rust_modules_use_one_unambiguous_layout() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut dual_forms = Vec::new();
    collect_files(&root, &mut |path| {
        if path.extension().and_then(|extension| extension.to_str()) != Some("rs")
            || path.file_stem().and_then(|stem| stem.to_str()) == Some("mod")
        {
            return;
        }
        let module_directory = path.with_extension("");
        if module_directory.is_dir() {
            dual_forms.push(format!(
                "{} and {}/",
                path.strip_prefix(&root).unwrap().display(),
                module_directory.strip_prefix(&root).unwrap().display()
            ));
        }
    });
    assert!(dual_forms.is_empty(), "{}", dual_forms.join("\n"));
}

#[test]
fn core_has_no_mcp_or_npm_runtime_ownership() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifest = fs::read_to_string(root.join("Cargo.toml")).unwrap();
    assert!(!manifest.contains("mcport"));
    assert!(!manifest.contains("notify"));
    assert!(!root.join("src/mcp").exists());
    assert!(!root.join("npm/weavatrix/package.json").exists());
    assert!(!root.join(".github/workflows/npm-release.yml").exists());
}

fn collect_directories(root: &Path, visit: &mut impl FnMut(&Path)) {
    if !root.exists() {
        return;
    }
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        visit(&directory);
        let mut entries = fs::read_dir(&directory)
            .unwrap_or_else(|error| panic!("{}: {error}", directory.display()))
            .map(|entry| entry.expect("read directory entry").path())
            .collect::<Vec<PathBuf>>();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                pending.push(path);
            }
        }
    }
}

fn collect_files(root: &Path, visit: &mut impl FnMut(&Path)) {
    if !root.exists() {
        return;
    }
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        let mut entries = fs::read_dir(&directory)
            .unwrap_or_else(|error| panic!("{}: {error}", directory.display()))
            .map(|entry| entry.expect("read directory entry").path())
            .collect::<Vec<PathBuf>>();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                pending.push(path);
            } else {
                visit(&path);
            }
        }
    }
}

fn physical_lines(source: &str) -> usize {
    source.bytes().filter(|byte| *byte == b'\n').count()
        + usize::from(!source.is_empty() && !source.ends_with('\n'))
}

#[test]
#[cfg(feature = "lang-rust")]
fn detection_reads_a_pattern_when_the_title_is_wrong() {
    let fixture = GitFixture::new();
    fixture.write(
        "src/lib.rs",
        "pub mod boundary;\npub mod disk;\npub mod make;\n",
    );
    fixture.write(
        "src/boundary/mod.rs",
        "pub trait Store { fn load(&self) -> u32; fn save(&self, value: u32); }\n",
    );
    fixture.write(
        "src/disk/mod.rs",
        "use crate::boundary::Store;\npub struct Disk;\nimpl Store for Disk {\n    fn load(&self) -> u32 { 1 }\n    fn save(&self, _value: u32) {}\n}\n",
    );
    fixture.write(
        "src/make/mod.rs",
        "use crate::boundary::Store;\nuse crate::disk::Disk;\npub fn make_one() -> Disk { Disk }\n",
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = operations::call(&mut engine, "architecture_inventory", json!({})).unwrap();
    let patterns = report["architecture_hypotheses"]["detection"]["patterns"]
        .as_array()
        .unwrap();
    let repository = patterns
        .iter()
        .find(|item| item["name"] == "repository")
        .unwrap_or_else(|| panic!("{report}"));
    let factory = patterns
        .iter()
        .find(|item| item["name"] == "factory_method")
        .unwrap_or_else(|| panic!("{report}"));
    assert_eq!(repository["status"], "SUPPORTED", "{report}");
    assert_eq!(factory["status"], "SUPPORTED", "{report}");
    let evidence = factory["evidence"].as_array().unwrap();
    assert!(
        evidence.iter().any(|item| item["cue"] == "shape"),
        "{report}"
    );
}

#[test]
#[cfg(feature = "lang-rust")]
fn detection_names_an_unfinished_port_and_a_structural_impl() {
    let fixture = GitFixture::new();
    fixture.write("src/lib.rs", "pub mod port;\n");
    fixture.write(
        "src/port/mod.rs",
        "pub trait Store { fn load(&self) -> u32; fn save(&self, value: u32); }\npub struct Disk;\nimpl Store for Disk { fn load(&self) -> u32 { 1 } fn save(&self, _value: u32) {} }\n",
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = operations::call(&mut engine, "architecture_inventory", json!({})).unwrap();
    let detection = &report["architecture_hypotheses"]["detection"];
    let patterns = detection["patterns"].as_array().unwrap();
    let repository = patterns
        .iter()
        .find(|item| item["name"] == "repository")
        .unwrap_or_else(|| panic!("{report}"));
    assert_eq!(repository["status"], "CANDIDATE", "{report}");
    let gap = detection["gaps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["kind"] == "unfinished" && item["pattern"] == "repository")
        .unwrap_or_else(|| panic!("{report}"));
    assert_eq!(gap["status"], "CANDIDATE", "{report}");
    assert_eq!(detection["health"]["status"], "CANDIDATE", "{report}");
    assert_eq!(detection["health"]["gaps"].as_u64(), Some(1), "{report}");
    rule_table_rows_stay_requestable(&mut engine, detection);

    let fixture = GitFixture::new();
    fixture.write(
        "src/lib.rs",
        "pub mod boundary;\npub mod disk;\npub mod make;\n",
    );
    fixture.write(
        "src/boundary/mod.rs",
        "pub trait Store { fn load(&self) -> u32; fn save(&self, value: u32); }\n",
    );
    fixture.write(
        "src/disk/mod.rs",
        "pub struct Disk;\nimpl Disk { pub fn load(&self) -> u32 { 1 } pub fn save(&self, _value: u32) {} }\n",
    );
    fixture.write(
        "src/make/mod.rs",
        "use crate::boundary::Store;\nuse crate::disk::Disk;\npub fn make_one(_store: &dyn Store) -> Disk { Disk }\n",
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = operations::call(&mut engine, "architecture_inventory", json!({})).unwrap();
    let patterns = report["architecture_hypotheses"]["detection"]["patterns"]
        .as_array()
        .unwrap();
    let repository = patterns
        .iter()
        .find(|item| item["name"] == "repository")
        .unwrap_or_else(|| panic!("{report}"));
    assert_eq!(repository["status"], "SUPPORTED", "{report}");
    let detection = &report["architecture_hypotheses"]["detection"];
    assert_eq!(
        detection["architecture"]["name"], "ports_and_adapters",
        "{report}"
    );
    assert_eq!(detection["architecture"]["status"], "CANDIDATE", "{report}");
    assert_eq!(
        detection["architecture"]["basis"], "cross-directory ports point inward",
        "{report}"
    );
    assert_eq!(detection["health"]["status"], "CANDIDATE", "{report}");
    assert_eq!(
        detection["health"]["style"], "ports_and_adapters",
        "{report}"
    );
}

/// The summary counts the rule table; its rows are behind `response_detail`.
#[cfg(feature = "lang-rust")]
fn rule_table_rows_stay_requestable(engine: &mut Weavatrix, detection: &blazingly_json::Value) {
    assert!(detection.get("closure").is_none(), "{detection}");
    let rows = json!({"response_detail": "full"});
    let unabridged = operations::call(engine, "architecture_inventory", rows).unwrap();
    let closure = unabridged["architecture_hypotheses"]["detection"]["closure"]
        .as_array()
        .unwrap();
    let proof = |name: &str| {
        let row = closure.iter().find(|item| item["name"] == name);
        row.unwrap()["proof"].as_str().unwrap().to_owned()
    };
    assert_eq!(proof("repository"), "shape");
    assert_eq!(proof("bridge"), "title");
    assert_eq!(proof("singleton"), "hint");
    let counted = &detection["rule_reference"];
    assert_eq!(counted["patterns_total"], closure.len(), "{detection}");
    for kind in ["shape", "hint", "title"] {
        let rows = closure.iter().filter(|item| item["proof"] == kind).count();
        assert_eq!(counted["closure"][kind], rows, "{detection}");
    }
}
