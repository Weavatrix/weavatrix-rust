//! Paging of the full architecture inventory: every list continues from one
//! cursor, and the full row form keeps its provenance.

use crate::support::GitFixture;
use blazingly_json::{Value, json};
use weavatrix_rust::{Weavatrix, tools};

fn call(engine: &mut Weavatrix, name: &str, args: Value) -> Value {
    tools::call(engine, name, args).unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn ids(report: &Value, key: &str) -> Vec<String> {
    report[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap_or_default().to_owned())
        .collect()
}

fn named(report: &Value, pointer: &str) -> bool {
    report["page_truncated"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item == pointer)
}

#[test]
fn full_architecture_inventory_pages_every_list_and_full_rows_keep_provenance() {
    let fixture = GitFixture::new();
    for index in 0..60 {
        let next = (index + 1) % 60;
        fixture.write(
            &format!("unit_{index:02}/a.js"),
            &format!("import {{ value as next }} from '../unit_{next:02}/a.js';\nexport const value = next;\n"),
        );
    }
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let first = call(
        &mut engine,
        "architecture_inventory",
        json!({"detail": "full"}),
    );
    assert_eq!(first["components"].as_array().unwrap().len(), 50, "{first}");
    assert_eq!(first["components_total"], 60);
    assert!(named(&first, "/components"), "{first}");
    assert_eq!(first["status"], "INCOMPLETE");
    assert_eq!(first["response_detail"], "compact");
    assert!(
        first["edges"][0]["evidence_sample"][0]
            .get("provenance")
            .is_none()
    );
    let cursor = first["next_edge_cursor"].as_str().unwrap().to_owned();
    let next = call(
        &mut engine,
        "architecture_inventory",
        json!({"detail": "full", "edge_cursor": cursor}),
    );
    // The cursor continues the components too: no row repeats, none is lost.
    let mut every = ids(&first, "components");
    every.extend(ids(&next, "components"));
    let distinct = every.iter().collect::<std::collections::BTreeSet<_>>();
    assert_eq!((every.len(), distinct.len()), (60, 60), "{next}");
    assert!(!named(&next, "/components"), "{next}");
    assert!(next.get("architecture_hypotheses").is_none());
    assert_eq!(
        next["repeated_sections_omitted"],
        json!(["architecture_hypotheses"])
    );
    assert_eq!(
        first["edges_returned"].as_u64().unwrap() + next["edges_returned"].as_u64().unwrap(),
        first["edges_total"].as_u64().unwrap()
    );

    let full = call(
        &mut engine,
        "architecture_inventory",
        json!({"response_detail": "full"}),
    );
    assert_eq!(full["detail"], "full");
    assert!(
        full["edges"][0]["evidence_sample"][0]["provenance"].is_object(),
        "{full}"
    );
    assert!(full["components"][0]["entity_key"].is_object());
    assert_eq!(full["components_total"], first["components_total"]);
    assert_eq!(full["analysis_id"], first["analysis_id"]);
    assert_eq!(ids(&full, "components"), ids(&first, "components"));
    assert!(
        tools::call(
            &mut engine,
            "architecture_inventory",
            json!({"detail": "full", "response_detail": "everything"}),
        )
        .is_err()
    );
}
