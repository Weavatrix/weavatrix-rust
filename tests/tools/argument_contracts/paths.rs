//! Caller paths name repository files however they are spelled, and a path
//! that names nothing is an error rather than a fallback answer.

use super::{error, small_app};
use blazingly_json::json;
use weavatrix_rust::{Weavatrix, tools};

const CONTRACT: &str = r#"{
  "architectureContractV": 1,
  "components": [
    {"id": "app", "paths": ["src/hub.js"]},
    {"id": "lib", "paths": ["src/lib"]}
  ],
  "dependencyRules": [
    {"id": "lib-is-inward", "action": "forbid", "from": ["lib"], "to": ["app"], "kinds": ["imports"]}
  ]
}
"#;

#[test]
fn prepare_change_normalizes_every_spelling_of_a_repository_file() {
    let fixture = small_app();
    fixture.write(".weavatrix/architecture.json", CONTRACT);
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let canonical = fixture.root.canonicalize().unwrap();
    let root = canonical.to_string_lossy().replace("\\\\?\\", "");
    let absolute = format!("{root}/src/lib/util.js");
    let report = tools::call(
        &mut engine,
        "prepare_change",
        json!({"files": ["src\\lib\\util.js", "./src/lib/util.js", absolute]}),
    )
    .unwrap();
    for row in report["files"].as_array().unwrap() {
        assert_eq!(row["file"], "src/lib/util.js", "{report}");
        assert_eq!(row["component"], "lib", "{report}");
        assert_eq!(row["rules"].as_array().unwrap().len(), 1, "{report}");
    }
    let outside = std::env::temp_dir().join("elsewhere.js");
    let message = error(
        &mut engine,
        "prepare_change",
        json!({"files": [outside.to_string_lossy()]}),
    );
    assert!(
        message.contains("not a path inside the repository"),
        "{message}"
    );
    let message = error(
        &mut engine,
        "prepare_change",
        json!({"files": ["src/../../etc/passwd"]}),
    );
    assert!(
        message.contains("not a path inside the repository"),
        "{message}"
    );
}

#[test]
fn ci_protection_refuses_an_empty_list_and_a_missing_file() {
    let fixture = small_app();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let message = error(&mut engine, "ci_protection", json!({"files": []}));
    assert!(message.contains("at least one"), "{message}");
    let message = error(
        &mut engine,
        "ci_protection",
        json!({"files": ["does/not/exist.rs"]}),
    );
    assert!(message.contains("does not exist"), "{message}");
    let report = tools::call(
        &mut engine,
        "ci_protection",
        json!({"files": [".\\src\\hub.js"]}),
    )
    .unwrap();
    assert!(report.to_string().contains("src/hub.js"), "{report}");
}
