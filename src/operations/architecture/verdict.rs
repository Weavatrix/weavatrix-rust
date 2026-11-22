//! The architecture verdict, for the contract on disk or a caller's candidate.

use super::{budgets, contract, rules};
use crate::engine::RepositoryState;
use blazingly_json::{Value, json};
use std::collections::BTreeSet;

/// Rows each verdict list of a candidate preview keeps.
const PREVIEW_ROWS: usize = 20;

pub fn verify(state: &RepositoryState) -> Result<Value, String> {
    let Some(value) = contract::load_optional(state)? else {
        return Ok(json!({
            "state": "NOT_CONFIGURED",
            "enforceable": false,
            "new": [],
            "existing": [],
            "excepted": [],
            "fixed": [],
            "starter": contract::starter(state),
            "remediation": contract::remediation(),
            "write": "NONE"
        }));
    };
    let mut report = verdict(state, &value)?;
    if let Some(object) = report.as_object_mut() {
        object.insert("contract".to_owned(), json!(".weavatrix/architecture.json"));
    }
    Ok(report)
}

/// `get_architecture_contract` with `action: preview` and a
/// `candidate_contract`: the candidate is validated exactly as the contract
/// on disk would be, and the verdict it would produce is returned. Nothing is
/// written. An invalid candidate is an error, never a silent fallback to the
/// configured contract.
pub(super) fn preview_candidate(
    state: &RepositoryState,
    candidate: &Value,
) -> Result<Value, String> {
    if candidate
        .get("components")
        .and_then(Value::as_array)
        .is_none()
    {
        return Err("candidate_contract has no components array".to_owned());
    }
    let mut verification =
        verdict(state, candidate).map_err(|error| format!("candidate_contract: {error}"))?;
    // A draft can match thousands of edges; each list keeps its first rows
    // and states its total, and the verdict reads every row.
    let mut truncated = false;
    if let Some(object) = verification.as_object_mut() {
        for key in ["new", "existing", "excepted", "warnings", "fixed"] {
            let Some(rows) = object.get_mut(key).and_then(Value::as_array_mut) else {
                continue;
            };
            let total = rows.len();
            rows.truncate(PREVIEW_ROWS);
            truncated |= total > PREVIEW_ROWS;
            object.insert(format!("{key}_total"), json!(total));
        }
        object.insert("truncated".to_owned(), json!(truncated));
    }
    Ok(json!({
        "state": "PREVIEW",
        "source": "candidate_contract",
        "contract": candidate,
        "verification": verification,
        "write": "NONE"
    }))
}

fn verdict(state: &RepositoryState, value: &Value) -> Result<Value, String> {
    rules::validate(value)?;
    budgets::validate(value)?;
    let baseline = value
        .pointer("/ratchet/baseline/fingerprints")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<BTreeSet<_>>();
    let accepted = accepted_exceptions(value);
    let violations = super::all_violations(state, value)?;
    let present = violations
        .iter()
        .filter_map(|item| item["fingerprint"].as_str().map(str::to_owned))
        .collect::<BTreeSet<_>>();
    let (excepted, active): (Vec<_>, Vec<_>) = violations
        .into_iter()
        .partition(|item| accepted.contains(item["fingerprint"].as_str().unwrap_or_default()));
    let (existing, new): (Vec<_>, Vec<_>) = active
        .into_iter()
        .partition(|item| baseline.contains(item["fingerprint"].as_str().unwrap_or_default()));
    // A warn-severity rule reports without blocking; only error rules gate.
    let (warnings, new): (Vec<_>, Vec<_>) = new
        .into_iter()
        .partition(|item| item["rule"]["severity"] == "warn");
    let fixed = baseline
        .iter()
        .filter(|fingerprint| !present.contains(**fingerprint))
        .collect::<Vec<_>>();
    Ok(json!({
        "state": if new.is_empty() {"PASS"} else {"BLOCKED"},
        "enforceable": true,
        "new": new,
        "existing": existing,
        "excepted": excepted,
        "warnings": warnings,
        "fixed": fixed
    }))
}

fn accepted_exceptions(value: &Value) -> BTreeSet<String> {
    value
        .get("exceptions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|exception| {
            exception.get("expires").is_none() || exception["active"] == Value::Bool(true)
        })
        .filter_map(|exception| exception.get("fingerprint")?.as_str().map(str::to_owned))
        .collect()
}
