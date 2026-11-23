//! The per-fingerprint views of the verdict: an explanation and an
//! exception proposal, each from the bucket the verification put it in.

use super::{capabilities, classify, contract, exceptions};
use crate::engine::RepositoryState;
use crate::operations::{arg_str, optional_str};
use blazingly_json::{Value, json};

pub(in crate::operations::architecture) fn explain(
    state: &RepositoryState,
    args: &Value,
) -> Result<Value, String> {
    let value = match configured(
        state,
        "Create and verify an architecture contract before explaining violations.",
    )? {
        Ok(value) => value,
        Err(response) => return Ok(response),
    };
    let fingerprint = arg_str(args, "fingerprint")?;
    let verdict = classify(state, &value)?;
    let Some((bucket, violation)) = verdict.find(fingerprint) else {
        return Ok(not_found(
            state,
            &value,
            fingerprint,
            "the fingerprint is not an active architecture violation",
        ));
    };
    Ok(json!({
        "state": "EXPLAINED",
        "fingerprint": fingerprint,
        "bucket": bucket,
        "blocking": bucket == "new",
        "violation": contract::brief(violation),
        "contract": ".weavatrix/architecture.json"
    }))
}

pub(in crate::operations::architecture) fn propose_exception(
    state: &RepositoryState,
    args: &Value,
) -> Result<Value, String> {
    let value = match configured(
        state,
        "Create and verify an architecture contract before proposing exceptions.",
    )? {
        Ok(value) => value,
        Err(response) => return Ok(response),
    };
    let fingerprint = arg_str(args, "fingerprint")?;
    let reason = arg_str(args, "reason")?.trim();
    if reason.is_empty() {
        return Err("reason must say why the violation is accepted; it is empty".to_owned());
    }
    let expires = optional_str(args, "expires")?;
    if expires.is_some_and(|date| exceptions::days(date).is_none()) {
        return Err("expires must be a YYYY-MM-DD date".to_owned());
    }
    let verdict = classify(state, &value)?;
    let Some((bucket, violation)) = verdict.find(fingerprint) else {
        return Ok(not_found(
            state,
            &value,
            fingerprint,
            "only an active architecture violation can be proposed as an exception",
        ));
    };
    if bucket == "excepted" {
        return Ok(json!({
            "state": "ALREADY_EXCEPTED",
            "fingerprint": fingerprint,
            "reason": "an exception in the contract already accepts this fingerprint",
            "write": "NONE"
        }));
    }
    let mut notes = Vec::new();
    match bucket {
        "warnings" => {
            notes.push("the violation comes from a warn-severity rule and does not block");
        }
        "existing" => notes.push("the fingerprint is in the ratchet baseline and does not block"),
        _ => {}
    }
    if expires.and_then(exceptions::has_passed) == Some(true) {
        notes.push(
            "expires has already passed, so verify_architecture would not honour this exception",
        );
    }
    let mut proposal = json!({"fingerprint": fingerprint, "reason": reason});
    if let (Some(expires), Some(object)) = (expires, proposal.as_object_mut()) {
        object.insert("expires".to_owned(), json!(expires));
    }
    proposal["violation"] = contract::brief(violation);
    Ok(json!({
        "state": "PROPOSAL_ONLY",
        "bucket": bucket,
        "proposal": proposal,
        "notes": notes,
        "write": "NONE"
    }))
}

/// A fingerprint that is not a contract violation; a capability finding says
/// which tool reported it.
fn not_found(state: &RepositoryState, value: &Value, fingerprint: &str, reason: &str) -> Value {
    let finding = capabilities::declared(value).and_then(|_| {
        let report = capabilities::verify(state, value, &json!({}));
        report
            .drifted
            .into_iter()
            .chain(report.orphaned)
            .find(|row| row["fingerprint"] == fingerprint)
    });
    if let Some(finding) = finding {
        json!({
            "state": "NOT_FOUND",
            "fingerprint": fingerprint,
            "reason": "the fingerprint is a verify_capabilities finding, not a dependency or budget violation",
            "capability_finding": finding
        })
    } else {
        json!({"state": "NOT_FOUND", "fingerprint": fingerprint, "reason": reason})
    }
}

/// The loaded contract, or the not-configured answer to return instead.
fn configured(state: &RepositoryState, reason: &str) -> Result<Result<Value, Value>, String> {
    Ok(match contract::load_optional(state)? {
        Some(value) => Ok(value),
        None => Err(contract::not_configured(state, reason)),
    })
}
