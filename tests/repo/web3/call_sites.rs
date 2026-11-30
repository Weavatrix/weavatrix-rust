use crate::web3_support::{node_id, vault_engine};
use blazingly_json::{Value, json};
use weavatrix_rust::tools;

fn sites<'a>(traced: &'a Value, file: &str) -> Vec<&'a Value> {
    traced["call_sites"]
        .as_array()
        .unwrap_or_else(|| panic!("no call_sites in {traced}"))
        .iter()
        .filter(|row| row["file"] == file)
        .collect()
}

#[test]
fn mixed_usage_file_gives_its_call_site_as_its_own_row() {
    let (_fixture, mut engine) = vault_engine();
    let deposit = node_id(
        &engine,
        "web3.abi.function",
        "deposit(uint256)",
        "out/Vault.sol/Vault.json",
    );
    let traced = tools::call(&mut engine, "web3_trace", json!({ "label": deposit })).unwrap();
    assert_eq!(
        traced["call_sites"].as_array().unwrap().len(),
        2,
        "{traced}"
    );

    // deposit.ts has one clean call; mixed.ts calls deposit on line 18, right
    // after a writeContract(wallet, approval.request) on line 17 that passes
    // no object literal and must not swallow it.
    let clean = sites(&traced, "web/src/deposit.ts");
    assert_eq!(clean[0]["at"], "web/src/deposit.ts:6");
    let mixed = sites(&traced, "web/src/mixed.ts");
    assert_eq!(mixed.len(), 1, "{traced}");
    let row = mixed[0];
    assert_eq!(row["line"], 18, "{row}");
    assert_eq!(row["at"], "web/src/mixed.ts:18");
    assert_eq!(row["api"], "writeContract");
    assert_eq!(row["member_name"], "deposit");
    assert_eq!(row["member"], "deposit(uint256)");
    assert_eq!(row["binding"], "matched_artifact");
    assert_eq!(row["artifact"], "out/Vault.sol/Vault.json");
    assert_eq!(row["enclosing"]["label"], "depositAll");
    assert_eq!(row["hop"], 1);
    // The call site is also a step, in the same position as its row.
    let step = traced["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|step| step["id"] == row["id"])
        .unwrap();
    assert_eq!(step["at"], "web/src/mixed.ts:18");
}

#[test]
fn a_call_passing_a_variable_is_an_unresolved_call_site_not_a_hole() {
    let (_fixture, mut engine) = vault_engine();
    let inventory = tools::call(&mut engine, "web3_inventory", json!({})).unwrap();
    let mut in_mixed: Vec<u64> = inventory["consumers"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["file"] == "web/src/mixed.ts")
        .map(|row| row["span"]["start"]["line"].as_u64().unwrap())
        .collect();
    in_mixed.sort_unstable();
    assert_eq!(in_mixed, [8, 14, 17, 18], "every viem call is listed");
    let dynamic = node_id(
        &engine,
        "web3.consumer",
        "writeContract#3",
        "web/src/mixed.ts",
    );
    let traced = tools::call(&mut engine, "web3_trace", json!({ "label": dynamic })).unwrap();
    assert_eq!(traced["call_sites"][0]["binding"], "unresolved");
    assert_eq!(traced["call_sites"][0]["artifact"], Value::Null);
    assert_eq!(traced["call_sites"][0]["at"], "web/src/mixed.ts:17");
}

#[test]
fn an_import_of_a_missing_artifact_is_not_matched() {
    let (fixture, mut engine) = vault_engine();
    // withdraw.ts imports ./abis/Vault.json, which this repository lacks.
    assert!(!fixture.root.join("web/src/abis/Vault.json").exists());
    let withdraw = node_id(
        &engine,
        "web3.consumer",
        "writeContract#1",
        "web/src/withdraw.ts",
    );
    let traced = tools::call(&mut engine, "web3_trace", json!({ "label": withdraw })).unwrap();
    let row = &traced["call_sites"][0];
    assert_eq!(row["binding"], "artifact_not_found", "{traced}");
    assert_eq!(row["artifact"], Value::Null);
    assert_eq!(row["member_name"], "withdraw");
    assert_eq!(traced["selected"]["artifact"], Value::Null);
    assert!(!traced.to_string().contains("matched_artifact"), "{traced}");

    let context = tools::call(&mut engine, "web3_context", json!({ "label": withdraw })).unwrap();
    assert!(
        !context.to_string().contains("matched_artifact"),
        "{context}"
    );
}

#[test]
fn every_artifact_a_row_cites_exists_on_disk() {
    let (fixture, mut engine) = vault_engine();
    let mut cited = 0;
    for (label, file) in [
        ("deposit(uint256)", "out/Vault.sol/Vault.json"),
        ("balanceOf(address)", "out/Vault.sol/Vault.json"),
        ("balanceOf(address)", "out/Token.sol/Token.json"),
        ("approve(address,uint256)", "out/Token.sol/Token.json"),
    ] {
        let member = node_id(&engine, "web3.abi.function", label, file);
        let traced = tools::call(&mut engine, "web3_trace", json!({ "label": member })).unwrap();
        for row in traced["call_sites"].as_array().unwrap() {
            let artifact = row["artifact"]
                .as_str()
                .expect("a bound row cites its artifact");
            assert_eq!(artifact, file, "{row}");
            assert!(
                fixture.root.join(artifact).is_file(),
                "{artifact} is not on disk"
            );
            cited += 1;
        }
        let context = tools::call(&mut engine, "web3_context", json!({ "label": member })).unwrap();
        for row in context["consumers"].as_array().unwrap() {
            assert_eq!(row["artifact"], file, "{row}");
            assert!(row["at"].as_str().unwrap().contains(".ts:"), "{row}");
        }
    }
    assert!(cited >= 5, "{cited} bound call sites were checked");
}

#[test]
fn the_other_web3_tools_keep_their_answers() {
    let (_fixture, mut engine) = vault_engine();
    let inventory = tools::call(&mut engine, "web3_inventory", json!({})).unwrap();
    assert_eq!(inventory["artifacts"].as_array().unwrap().len(), 2);
    assert_eq!(inventory["members"].as_array().unwrap().len(), 7);
    assert_eq!(inventory["consumers"].as_array().unwrap().len(), 8);
    assert_eq!(inventory["bounds"]["truncated"], false);

    let deposit = node_id(
        &engine,
        "web3.abi.function",
        "deposit(uint256)",
        "out/Vault.sol/Vault.json",
    );
    let context = tools::call(&mut engine, "web3_context", json!({ "label": deposit })).unwrap();
    let mut files: Vec<&str> = context["consumers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["file"].as_str().unwrap())
        .collect();
    files.sort_unstable();
    assert_eq!(files, ["web/src/deposit.ts", "web/src/mixed.ts"]);
    assert!(
        context["consumers"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["binding"] == "matched_artifact")
    );
}
