use super::annotate_unapplied;
use blazingly_json::json;

#[test]
fn an_unapplied_budget_is_recorded_and_the_answer_is_kept() {
    let budgeted = json!({"label": "value", "token_budget": 800});
    let mut report = json!({"node": "value"});
    annotate_unapplied("inspect_symbol", &budgeted, &mut report).unwrap();
    assert_eq!(report["token_budget"]["applied"], false);
    assert_eq!(report["node"], "value");

    let mut applying = json!({"lines": []});
    annotate_unapplied("read_source", &budgeted, &mut applying).unwrap();
    assert!(
        applying.get("token_budget").is_none(),
        "an operation that applies the budget reports it itself"
    );

    let mut unbudgeted = json!({"node": "value"});
    annotate_unapplied("inspect_symbol", &json!({}), &mut unbudgeted).unwrap();
    assert!(unbudgeted.get("token_budget").is_none());
}

#[test]
fn a_real_trim_receipt_is_kept() {
    let mut report = json!({
        "restrictions": ["gate", "review", "deploy", "release", "notify"]
    });
    super::fit(&mut report, Some(4), &["/restrictions"]);
    assert_eq!(report["token_budget"]["applied"], true);
    let dropped = report["token_budget"]["dropped_items"].clone();
    assert_ne!(dropped, json!(0));
    annotate_unapplied("ci_restrictions", &json!({"token_budget": 4}), &mut report).unwrap();
    assert_eq!(report["token_budget"]["applied"], true);
    assert_eq!(report["token_budget"]["dropped_items"], dropped);

    let mut unlisted = report.clone();
    annotate_unapplied(
        "not_a_budgeted_tool",
        &json!({"token_budget": 4}),
        &mut unlisted,
    )
    .unwrap();
    assert_eq!(unlisted["token_budget"]["applied"], true);
    assert_eq!(unlisted["token_budget"]["dropped_items"], dropped);
}
