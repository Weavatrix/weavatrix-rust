use crate::web3_support::{node_id, vault_engine};
use blazingly_json::{Value, json};
use weavatrix_rust::tools;

fn steps(traced: &Value) -> Vec<&Value> {
    traced["steps"].as_array().unwrap().iter().collect()
}

fn hop(step: &Value) -> u64 {
    step["hop"].as_u64().unwrap()
}

fn by_label<'a>(traced: &'a Value, label: &str) -> &'a Value {
    steps(traced)
        .into_iter()
        .find(|step| step["label"] == label)
        .unwrap_or_else(|| panic!("{label} is not in the walk"))
}

#[test]
fn default_depth_is_eight_and_the_catalog_says_so() {
    let (_fixture, mut engine) = vault_engine();
    let deposit = node_id(
        &engine,
        "web3.abi.function",
        "deposit(uint256)",
        "out/Vault.sol/Vault.json",
    );
    let traced = tools::call(&mut engine, "web3_trace", json!({ "label": deposit })).unwrap();
    assert_eq!(traced["bounds"]["depth"], 8);
    // member -> call site -> depositAll -> the click handler that calls it.
    let caller = by_label(&traced, "onDepositClick");
    assert_eq!(hop(caller), 3);
    assert_eq!(caller["relation"], "calls");

    let tool = tools::catalog()
        .into_iter()
        .find(|tool| tool.name == "web3_trace")
        .unwrap();
    assert!(
        tool.description.contains("default 8"),
        "{}",
        tool.description
    );
    assert!(tool.description.contains("default 64"));
    let depth = &tool.input_schema["properties"]["depth"];
    assert_eq!(depth["default"], 8);
    assert_eq!(depth["maximum"], 32);
    assert_eq!(tool.input_schema["properties"]["max_nodes"]["maximum"], 500);
}

#[test]
fn bounds_match_their_description_and_name_the_argument() {
    let (_fixture, mut engine) = vault_engine();
    let label = node_id(
        &engine,
        "web3.abi.function",
        "deposit(uint256)",
        "out/Vault.sol/Vault.json",
    );
    let at_cap = tools::call(
        &mut engine,
        "web3_trace",
        json!({ "label": label, "max_nodes": 500 }),
    )
    .unwrap();
    assert_eq!(at_cap["bounds"]["max_nodes"], 500);
    for bad in [0, 501] {
        let error = tools::call(
            &mut engine,
            "web3_trace",
            json!({ "label": label, "max_nodes": bad }),
        )
        .unwrap_err();
        assert!(
            error.contains("max_nodes must be between 1 and 500"),
            "{error}"
        );
    }
    let artifact = "out/Vault.sol/Vault.json";
    let mut impact = |count: u64| {
        tools::call(
            &mut engine,
            "web3_impact",
            json!({ "baseline": artifact, "candidate": artifact, "max_results": count }),
        )
    };
    assert!(impact(500).is_ok(), "the description says 1 to 500");
    assert!(
        impact(501)
            .unwrap_err()
            .contains("max_results must be between 1 and 500")
    );
    let inventory = tools::call(&mut engine, "web3_inventory", json!({ "max_results": 0 }));
    assert!(inventory.unwrap_err().contains("max_results must be"));
    let context = tools::call(
        &mut engine,
        "web3_context",
        json!({ "label": label, "max_related": 201 }),
    );
    assert!(
        context
            .unwrap_err()
            .contains("max_related must be between 1 and 200")
    );
}

#[test]
fn walk_never_bridges_through_files_or_the_repository() {
    let (_fixture, mut engine) = vault_engine();
    let deposit = node_id(
        &engine,
        "web3.abi.function",
        "deposit(uint256)",
        "out/Vault.sol/Vault.json",
    );
    let traced = tools::call(
        &mut engine,
        "web3_trace",
        json!({ "label": deposit, "depth": 32, "max_nodes": 500 }),
    )
    .unwrap();
    let text = traced["steps"].to_string();
    for step in steps(&traced) {
        let kind = step["kind"].as_str().unwrap();
        assert!(
            !["file", "repository", "package", "module", "unknown"].contains(&kind),
            "{step}"
        );
        assert!(
            [
                Value::Null,
                json!("web3.binds"),
                json!("calls"),
                json!("enclosed_by")
            ]
            .contains(&step["relation"]),
            "{step}"
        );
    }
    for stranger in [
        "unrelated.ts",
        "chain.ts",
        "withdraw.ts",
        "balance.ts",
        "package.json",
    ] {
        assert!(
            !text.contains(stranger),
            "{stranger} reached the walk: {text}"
        );
    }
    let labels: Vec<_> = steps(&traced).iter().map(|s| s["label"].clone()).collect();
    assert!(labels.contains(&json!("depositAll")), "{labels:?}");
    assert!(labels.contains(&json!("onDepositClick")), "{labels:?}");
    // The seed's own contract is not a hub either: deposit's siblings stay out.
    assert!(!labels.contains(&json!("withdraw(uint256)")), "{labels:?}");
    assert!(!labels.contains(&json!("Vault")), "{labels:?}");
}

#[test]
fn hops_are_minimal_and_come_nearest_first() {
    let (_fixture, mut engine) = vault_engine();
    for top in ["hubTop", "hubBottom"] {
        let traced = tools::call(
            &mut engine,
            "web3_trace",
            json!({ "label": top, "depth": 8, "max_nodes": 100 }),
        )
        .unwrap();
        let rows = steps(&traced);
        let hops: Vec<u64> = rows.iter().map(|step| hop(step)).collect();
        assert!(hops.windows(2).all(|pair| pair[0] <= pair[1]), "{hops:?}");
        // sinkNode is two calls away through viaShort, however the longer
        // viaLongStart -> viaLongEnd route is reached first.
        assert_eq!(hop(by_label(&traced, "sinkNode")), 2, "{top}");
        assert_eq!(hop(by_label(&traced, "viaShort")), 1, "{top}");
        assert_eq!(hop(by_label(&traced, "viaLongStart")), 1, "{top}");
        assert_eq!(hop(by_label(&traced, "viaLongEnd")), 2, "{top}");
        for step in rows.iter().skip(1) {
            let via = step["via"].as_str().unwrap();
            let parent = rows.iter().find(|row| row["id"] == via).unwrap();
            assert_eq!(hop(step), hop(parent) + 1, "{step}");
        }
    }
}
