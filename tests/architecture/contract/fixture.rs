//! A two-component repository whose domain imports its infrastructure, the
//! contract that forbids it, and calls against it.

use crate::support::GitFixture;
use blazingly_json::{Value, json};
use weavatrix_rust::{Weavatrix, tools};

pub(crate) fn layered() -> GitFixture {
    let fixture = GitFixture::new();
    fixture.write(
        "src/domain/user.js",
        "import { db } from '../infra/db.js';\nexport const user = db;\n",
    );
    fixture.write("src/infra/db.js", "export const db = 1;\n");
    fixture
}

pub(crate) fn forbid() -> Value {
    json!({
        "id": "domain-no-infra",
        "action": "forbid",
        "from": ["domain"],
        "to": ["infra"],
        "kinds": ["imports"]
    })
}

/// The contract with `domain` declared at `domain_path`.
pub(crate) fn contract(domain_path: &str, rules: &Value) -> Value {
    json!({
        "architectureContractV": 1,
        "components": [
            {"id": "domain", "paths": [domain_path]},
            {"id": "infra", "paths": ["src/infra"]}
        ],
        "dependencyRules": rules,
        "ratchet": {"baseline": {"fingerprints": []}}
    })
}

pub(crate) fn write(fixture: &GitFixture, contract: &Value) {
    fixture.write(
        ".weavatrix/architecture.json",
        &blazingly_json::to_string_pretty(contract).unwrap(),
    );
}

pub(crate) fn call(fixture: &GitFixture, tool: &str, args: Value) -> Result<Value, String> {
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    tools::call(&mut engine, tool, args)
}

pub(crate) fn verify(fixture: &GitFixture) -> Value {
    call(fixture, "verify_architecture", json!({})).unwrap()
}

pub(crate) fn verify_error(fixture: &GitFixture) -> String {
    call(fixture, "verify_architecture", json!({}))
        .expect_err("a contract the engine cannot evaluate must not verify")
}

/// The single blocking fingerprint of the layered repository.
pub(crate) fn blocking_fingerprint(fixture: &GitFixture) -> String {
    let report = verify(fixture);
    assert_eq!(report["state"], "BLOCKED", "{report}");
    report["new"][0]["fingerprint"].as_str().unwrap().to_owned()
}
