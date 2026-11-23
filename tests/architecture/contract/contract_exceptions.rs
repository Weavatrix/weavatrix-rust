//! architecture-3 and -16: exception expiry, ignored and stale exceptions,
//! and what a proposal accepts.

use crate::contract_fixture::{
    blocking_fingerprint, call, contract, forbid, layered, verify, write,
};
use blazingly_json::{Value, json};

fn excepting(exceptions: Value) -> Value {
    let mut declared = contract("src/domain", &json!([forbid()]));
    declared["exceptions"] = exceptions;
    declared
}

#[test]
fn the_tools_own_proposal_is_honoured_until_it_expires() {
    let fixture = layered();
    write(&fixture, &contract("src/domain", &json!([forbid()])));
    let fingerprint = blocking_fingerprint(&fixture);
    let proposed = call(
        &fixture,
        "propose_architecture_exception",
        json!({"fingerprint": fingerprint, "reason": "legacy coupling", "expires": "2099-01-01"}),
    )
    .unwrap();
    assert_eq!(proposed["state"], "PROPOSAL_ONLY", "{proposed}");
    write(&fixture, &excepting(json!([proposed["proposal"].clone()])));
    let honoured = verify(&fixture);
    assert_eq!(honoured["state"], "PASS", "{honoured}");
    assert_eq!(honoured["excepted"][0]["fingerprint"], json!(fingerprint));

    write(
        &fixture,
        &excepting(
            json!([{"fingerprint": fingerprint, "reason": "old", "expires": "2000-01-01", "active": true}]),
        ),
    );
    let expired = verify(&fixture);
    assert_eq!(expired["state"], "BLOCKED", "{expired}");
    assert_eq!(expired["excepted"], json!([]), "{expired}");
    assert_eq!(
        expired["exceptions_ignored"][0]["fingerprint"],
        json!(fingerprint)
    );
    assert!(
        expired["exceptions_ignored"][0]["reason"]
            .as_str()
            .unwrap()
            .contains("expired on"),
        "{expired}"
    );
}

#[test]
fn switched_off_malformed_and_stale_exceptions_are_reported() {
    let fixture = layered();
    write(&fixture, &contract("src/domain", &json!([forbid()])));
    let fingerprint = blocking_fingerprint(&fixture);
    write(
        &fixture,
        &excepting(json!([
            {"fingerprint": fingerprint, "reason": "paused", "active": false},
            {"fingerprint": fingerprint, "reason": "typo", "expires": "next year"},
            {"fingerprint": "ffffffffffffffff", "reason": "gone"}
        ])),
    );
    let report = verify(&fixture);
    assert_eq!(report["state"], "BLOCKED", "{report}");
    let reasons = report["exceptions_ignored"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["reason"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    assert!(reasons[0].contains("active is false"), "{report}");
    assert!(reasons[1].contains("YYYY-MM-DD"), "{report}");
    assert_eq!(
        report["exceptions_stale"],
        json!(["ffffffffffffffff"]),
        "{report}"
    );
}

#[test]
fn proposals_validate_their_reason_and_expiry() {
    let fixture = layered();
    write(&fixture, &contract("src/domain", &json!([forbid()])));
    let fingerprint = blocking_fingerprint(&fixture);
    let propose = |args: Value| call(&fixture, "propose_architecture_exception", args);
    let empty = propose(json!({"fingerprint": fingerprint, "reason": "   "})).unwrap_err();
    assert!(empty.contains("reason"), "{empty}");
    let numeric =
        propose(json!({"fingerprint": fingerprint, "reason": "x", "expires": 12345})).unwrap_err();
    assert!(numeric.contains("expires"), "{numeric}");
    let shape =
        propose(json!({"fingerprint": fingerprint, "reason": "x", "expires": "01/01/2099"}))
            .unwrap_err();
    assert!(shape.contains("YYYY-MM-DD"), "{shape}");
    let past = propose(json!({"fingerprint": fingerprint, "reason": "x", "expires": "1999-01-01"}))
        .unwrap();
    assert_eq!(past["state"], "PROPOSAL_ONLY", "{past}");
    assert!(
        past["notes"][0]
            .as_str()
            .unwrap()
            .contains("already passed"),
        "{past}"
    );

    write(
        &fixture,
        &excepting(json!([{"fingerprint": fingerprint, "reason": "kept"}])),
    );
    let again = propose(json!({"fingerprint": fingerprint, "reason": "again"})).unwrap();
    assert_eq!(again["state"], "ALREADY_EXCEPTED", "{again}");
}
