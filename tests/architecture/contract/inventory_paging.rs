//! architecture-7, -11, -21, -22: one summary for one analysis, a cursor
//! that always advances, and page bounds that are refused rather than clamped.

use crate::support::GitFixture;
use blazingly_json::{Value, json};
use weavatrix_rust::{Weavatrix, tools};

fn chain(units: usize) -> GitFixture {
    let fixture = GitFixture::new();
    for index in 0..units {
        let next = (index + 1) % units;
        fixture.write(
            &format!("unit_{index:03}/a.js"),
            &format!(
                "import {{ value as next }} from '../unit_{next:03}/a.js';\nexport const value = next;\n"
            ),
        );
    }
    fixture
}

fn call(engine: &mut Weavatrix, tool: &str, args: Value) -> Value {
    tools::call(engine, tool, args).unwrap()
}

#[test]
fn the_contract_answer_attaches_the_inventory_summary_of_the_same_analysis() {
    let fixture = chain(230);
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let summary = call(&mut engine, "architecture_inventory", json!({}));
    assert!(summary["edges_total"].as_u64().unwrap() > 200, "{summary}");
    let contract = call(&mut engine, "get_architecture_contract", json!({}));
    let mut inventory = summary.clone();
    // The call envelope, not part of the summary view.
    inventory
        .as_object_mut()
        .unwrap()
        .remove("repository_context");
    assert_eq!(contract["observed"], inventory);
    assert_eq!(contract["observed"]["status"], "COMPLETE");
}

#[test]
fn following_the_cursor_under_a_tiny_budget_reaches_every_edge() {
    let fixture = chain(24);
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let mut args = json!({"detail": "full", "token_budget": 300});
    let mut seen = 0_u64;
    let mut offset = 0_u64;
    let mut total = None;
    for _ in 0..200 {
        let page = call(&mut engine, "architecture_inventory", args.clone());
        total.get_or_insert(page["edges_total"].as_u64().unwrap());
        seen += page["edges_returned"].as_u64().unwrap();
        let Some(cursor) = page["next_edge_cursor"].as_str() else {
            break;
        };
        let next = cursor.rsplit_once(':').unwrap().1.parse::<u64>().unwrap();
        assert!(next > offset, "the cursor must advance: {page}");
        offset = next;
        args = json!({"detail": "full", "token_budget": 300, "edge_cursor": cursor});
    }
    assert_eq!(Some(seen), total, "every edge is reachable");
}

#[test]
fn a_page_size_outside_the_bound_is_refused() {
    let fixture = chain(3);
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    for max in [json!(501), json!(0), json!("10")] {
        let error = tools::call(
            &mut engine,
            "architecture_inventory",
            json!({"max_results": max}),
        )
        .unwrap_err();
        assert!(error.contains("from 1 to 500"), "{max}: {error}");
    }
}

#[test]
#[cfg(feature = "clone")]
fn the_active_repository_joins_the_service_graph() {
    let active = GitFixture::new();
    active.write("package.json", "{\"name\":\"api\"}\n");
    active.write("src/index.js", "export const api = 1;\n");
    let consumer = GitFixture::new();
    consumer.write(
        "package.json",
        "{\"name\":\"web\",\"dependencies\":{\"api\":\"1.0.0\"}}\n",
    );
    consumer.write("src/index.js", "export const web = 1;\n");
    let mut engine = Weavatrix::open(&active.root).unwrap();
    let report = call(
        &mut engine,
        "architecture_inventory",
        json!({"repositories": [consumer.root.to_string_lossy()]}),
    );
    let services = &report["architecture_hypotheses"]["detection"]["services"];
    assert_eq!(services["active_repository_included"], true, "{report}");
    assert_eq!(services["nodes"].as_array().unwrap().len(), 2, "{report}");
    assert!(
        services["links"]
            .as_array()
            .is_some_and(|links| !links.is_empty()),
        "{report}"
    );
}
