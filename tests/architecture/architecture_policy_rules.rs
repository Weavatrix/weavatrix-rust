use crate::support::GitFixture;
use blazingly_json::{Value, json};
use weavatrix_rust::{Weavatrix, tools};

#[test]
fn detection_counts_uncontrolled_code_and_style_smells() {
    let fixture = GitFixture::new();
    fixture.write(
        "src/top.js",
        "export function exportsWork() { return 1; }\n",
    );
    fixture.write(
        "src/late.js",
        "function work(){return 1}\nfunction more(){return 2}\nfunction again(){return 3}\nfunction still(){return 4}\nimport { exportsWork } from './top.js';\n",
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(&mut engine, "architecture_inventory", json!({})).unwrap();
    let health = &report["architecture_hypotheses"]["detection"]["health"];
    let smells = health["smells"].as_array().unwrap();
    assert!(
        smells.iter().any(|item| item["name"] == "late_import"),
        "{report}"
    );
    assert!(
        smells.iter().any(|item| item["name"] == "named_export"),
        "{report}"
    );
    assert!(
        health["uncontrolled"].as_u64().unwrap_or(0) >= 1,
        "{report}"
    );
    assert_eq!(health["status"], "CANDIDATE", "{report}");
}

#[test]
fn detection_names_a_language_idiom() {
    let fixture = GitFixture::new();
    fixture.write("app/models/item.py", "class Item:\n    pass\n");
    fixture.write("app/views.py", "def index():\n    return 1\n");
    fixture.write("app/urls.py", "url = '/'\n");
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = tools::call(&mut engine, "architecture_inventory", json!({})).unwrap();
    let architecture = &report["architecture_hypotheses"]["detection"]["architecture"];
    assert_eq!(architecture["idiom"], "django", "{report}");
    assert_eq!(architecture["name"], "django", "{report}");
    assert_eq!(architecture["status"], "CANDIDATE", "{report}");
}

#[test]
#[cfg(feature = "clone")]
fn detection_links_services_across_repositories() {
    let left = GitFixture::new();
    left.write("package.json", "{\"name\":\"api\"}\n");
    left.write("src/index.js", "export const api = 1;\n");
    let right = GitFixture::new();
    right.write(
        "package.json",
        "{\"name\":\"web\",\"dependencies\":{\"api\":\"1.0.0\"}}\n",
    );
    right.write("src/index.js", "export const web = 1;\n");
    let mut engine = Weavatrix::open(&left.root).unwrap();
    let alone = tools::call(&mut engine, "architecture_inventory", json!({})).unwrap();
    assert!(
        alone["architecture_hypotheses"]["detection"]
            .get("services")
            .is_none(),
        "{alone}"
    );
    let linked = tools::call(
        &mut engine,
        "architecture_inventory",
        json!({"repositories": [left.root.to_string_lossy(), right.root.to_string_lossy()]}),
    )
    .unwrap();
    let services = &linked["architecture_hypotheses"]["detection"]["services"];
    assert!(
        services["links"].as_array().unwrap().iter().any(|link| {
            link["ecosystem"] == "npm"
                && link["package"] == "api"
                && link["from"].as_str().is_some()
                && link["to"].as_str().is_some()
        }),
        "{linked}"
    );
    let quiet_left = GitFixture::new();
    quiet_left.write("package.json", "{\"name\":\"left\"}\n");
    let quiet_right = GitFixture::new();
    quiet_right.write("package.json", "{\"name\":\"right\"}\n");
    let quiet = tools::call(
        &mut engine,
        "architecture_inventory",
        json!({"repositories": [
            quiet_left.root.to_string_lossy(),
            quiet_right.root.to_string_lossy()
        ]}),
    )
    .unwrap();
    let services = &quiet["architecture_hypotheses"]["detection"]["services"];
    assert_eq!(services["style"], "independent", "{quiet}");
    assert_eq!(services["status"], "INSUFFICIENT_EVIDENCE", "{quiet}");
    assert!(
        services["gaps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|gap| gap["name"] == "no_service_link"),
        "{quiet}"
    );
}

#[test]
fn transitive_forbid_returns_the_shortest_component_path() {
    let fixture = GitFixture::new();
    fixture.write(
        "src/ui/entry.js",
        "import '../service/orders.js';\nimport '../service/long-route.js';\n",
    );
    fixture.write("src/service/orders.js", "import '../infra/database.js';\n");
    fixture.write(
        "src/service/long-route.js",
        "import '../domain/order.js';\n",
    );
    fixture.write("src/domain/order.js", "import '../infra/database.js';\n");
    fixture.write("src/infra/database.js", "export const database = true;\n");

    write_contract(
        &fixture,
        &json!({
            "components": components(),
            "dependencyRules": [{
                "id": "ui-cannot-reach-infra",
                "action": "forbid",
                "from": ["ui"],
                "to": ["infra"],
                "kinds": ["imports"]
            }],
            "ratchet": {"baseline": {"fingerprints": []}}
        }),
    );
    assert_eq!(verify(&fixture)["state"], "PASS");

    write_contract(
        &fixture,
        &json!({
            "components": components(),
            "dependencyRules": [{
                "id": "ui-cannot-reach-infra",
                "action": "forbid",
                "reachability": "transitive",
                "from": ["ui"],
                "to": ["infra"],
                "kinds": ["imports"]
            }],
            "ratchet": {"baseline": {"fingerprints": []}}
        }),
    );
    let report = verify(&fixture);
    assert_eq!(report["state"], "BLOCKED");
    assert_eq!(report["new"].as_array().map(Vec::len), Some(1));
    assert_eq!(
        report["new"][0]["evidence"]["path_files"],
        json!([
            "src/ui/entry.js",
            "src/service/orders.js",
            "src/infra/database.js"
        ])
    );
}

#[test]
fn transitive_require_reports_only_source_files_without_a_path() {
    let fixture = GitFixture::new();
    fixture.write(
        "src/controllers/orders.js",
        "import '../service/orders.js';\n",
    );
    fixture.write("src/service/orders.js", "import '../auth/middleware.js';\n");
    fixture.write(
        "src/controllers/health.js",
        "import '../service/health.js';\n",
    );
    fixture.write("src/service/health.js", "export const health = true;\n");
    fixture.write("src/auth/middleware.js", "export const auth = true;\n");
    write_contract(
        &fixture,
        &json!({
            "components": components(),
            "dependencyRules": [{
                "id": "controllers-require-auth",
                "action": "require",
                "reachability": "transitive",
                "from": ["controllers"],
                "to": ["auth"],
                "kinds": ["imports"]
            }],
            "ratchet": {"baseline": {"fingerprints": []}}
        }),
    );

    let report = verify(&fixture);
    assert_eq!(report["state"], "BLOCKED");
    assert_eq!(report["new"].as_array().map(Vec::len), Some(1));
    assert_eq!(report["new"][0]["rule"]["id"], "controllers-require-auth");
    assert_eq!(
        report["new"][0]["source"]["file"],
        "src/controllers/health.js"
    );
}

#[test]
fn direct_require_accepts_one_hop_and_reports_missing_sources() {
    let fixture = GitFixture::new();
    fixture.write(
        "src/controllers/orders.js",
        "import '../auth/middleware.js';\n",
    );
    fixture.write("src/controllers/health.js", "export const health = true;\n");
    fixture.write("src/auth/middleware.js", "export const auth = true;\n");
    write_contract(
        &fixture,
        &json!({
            "components": components(),
            "dependencyRules": [{
                "id": "controllers-require-auth",
                "action": "require",
                "from": ["controllers"],
                "to": ["auth"],
                "kinds": ["imports"]
            }],
            "ratchet": {"baseline": {"fingerprints": []}}
        }),
    );

    let report = verify(&fixture);
    assert_eq!(report["new"].as_array().map(Vec::len), Some(1));
    assert_eq!(
        report["new"][0]["source"]["file"],
        "src/controllers/health.js"
    );
}

#[test]
fn unsupported_actions_and_reachability_fail_closed() {
    let fixture = GitFixture::new();
    fixture.write("src/ui/entry.js", "export const entry = true;\n");
    for (field, expected) in [
        (("action", "permit"), "permit"),
        (("reachability", "recursive"), "recursive"),
    ] {
        let mut rule = json!({
            "id": "unsupported",
            "action": "forbid",
            "from": ["ui"],
            "to": ["infra"],
            "kinds": ["imports"]
        });
        rule[field.0] = json!(field.1);
        write_contract(
            &fixture,
            &json!({
                "components": components(),
                "dependencyRules": [rule],
                "ratchet": {"baseline": {"fingerprints": []}}
            }),
        );
        let mut engine = Weavatrix::open(&fixture.root).unwrap();
        let error = tools::call(&mut engine, "verify_architecture", json!({}))
            .expect_err("unsupported policy vocabulary must not produce PASS");
        assert!(error.contains(expected), "unexpected error: {error}");
    }
}

fn components() -> Value {
    json!([
        {"id": "ui", "paths": ["src/ui"]},
        {"id": "controllers", "paths": ["src/controllers"]},
        {"id": "service", "paths": ["src/service"]},
        {"id": "domain", "paths": ["src/domain"]},
        {"id": "auth", "paths": ["src/auth"]},
        {"id": "infra", "paths": ["src/infra"]}
    ])
}

fn write_contract(fixture: &GitFixture, contract: &Value) {
    fixture.write(
        ".weavatrix/architecture.json",
        &blazingly_json::to_string_pretty(&contract).unwrap(),
    );
}

fn verify(fixture: &GitFixture) -> Value {
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    tools::call(&mut engine, "verify_architecture", json!({})).unwrap()
}
