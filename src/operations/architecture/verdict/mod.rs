//! The verdict on the active contract and the per-fingerprint views of it.
//!
//! `verify`, `explain` and `propose_exception` share one classification, so a
//! fingerprint is explained from the bucket the verification put it in, and
//! all three refuse a contract the verification would refuse.

mod explain;
mod preview;

pub(super) use explain::{explain, propose_exception};
pub(super) use preview::preview_candidate;

use super::{budgets, capabilities, contract, exceptions, rules};
use crate::engine::RepositoryState;
use crate::operations::{optional_u64, reject_unknown_arguments};
use blazingly_json::{Value, json};
use std::collections::BTreeSet;

/// Rows per verdict list when `max_results` is omitted; 0 returns every row.
const DEFAULT_MAX_RESULTS: u64 = 50;

/// Every active violation, in the bucket the ratchet puts it in.
pub(super) struct Verdict {
    new: Vec<Value>,
    existing: Vec<Value>,
    excepted: Vec<Value>,
    warnings: Vec<Value>,
    fixed: Vec<String>,
    diagnostics: Vec<Value>,
    ignored: Vec<Value>,
    stale: Vec<String>,
    strict: bool,
}

impl Verdict {
    fn blocking(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|row| row["severity"] == "error")
    }

    fn find(&self, fingerprint: &str) -> Option<(&'static str, &Value)> {
        [
            ("new", &self.new),
            ("existing", &self.existing),
            ("excepted", &self.excepted),
            ("warnings", &self.warnings),
        ]
        .into_iter()
        .find_map(|(bucket, rows)| {
            rows.iter()
                .find(|row| row["fingerprint"] == fingerprint)
                .map(|row| (bucket, row))
        })
    }
}

/// Everything the evaluators assume about the contract's shape.
pub(super) fn validate(value: &Value) -> Result<(), String> {
    rules::validate(value)?;
    budgets::validate(value)?;
    contract::validate(value)
}

fn classify(state: &RepositoryState, value: &Value) -> Result<Verdict, String> {
    validate(value)?;
    let strict = value["enforcement"] == "strict";
    let declared = value
        .pointer("/ratchet/baseline/fingerprints")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<BTreeSet<_>>();
    // A strict contract grandfathers nothing: a baselined violation still blocks.
    let baseline = if strict {
        BTreeSet::new()
    } else {
        declared.clone()
    };
    let review = exceptions::review(value);
    let violations = all_violations(state, value)?;
    let present = violations
        .iter()
        .filter_map(|item| item["fingerprint"].as_str().map(str::to_owned))
        .collect::<BTreeSet<_>>();
    let fingerprint = |item: &Value| item["fingerprint"].as_str().unwrap_or_default().to_owned();
    let (excepted, active): (Vec<_>, Vec<_>) = violations
        .into_iter()
        .partition(|item| review.accepted.contains(&fingerprint(item)));
    let (existing, new): (Vec<_>, Vec<_>) = active
        .into_iter()
        .partition(|item| baseline.contains(fingerprint(item).as_str()));
    // A warn-severity rule reports without blocking; only error rules gate.
    let (warnings, new): (Vec<_>, Vec<_>) = new
        .into_iter()
        .partition(|item| item["rule"]["severity"] == "warn");
    let fixed = declared
        .iter()
        .filter(|fingerprint| !present.contains(**fingerprint))
        .map(|fingerprint| (*fingerprint).to_owned())
        .collect();
    Ok(Verdict {
        new,
        existing,
        excepted,
        warnings,
        fixed,
        diagnostics: contract::diagnostics(state, value),
        ignored: review.ignored,
        stale: exceptions::stale(value, &present),
        strict,
    })
}

pub fn verify(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    reject_unknown_arguments(
        "verify_architecture",
        args,
        &["max_results", "token_budget"],
    )?;
    let limit = optional_u64(args, "max_results")?.unwrap_or(DEFAULT_MAX_RESULTS);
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
    let mut report = report(state, &value, limit)?;
    report["contract"] = json!(".weavatrix/architecture.json");
    Ok(report)
}

/// The verdict on `value`, each list cut to `limit` rows beside its total.
fn report(state: &RepositoryState, value: &Value, limit: u64) -> Result<Value, String> {
    let verdict = classify(state, value)?;
    let blocking = verdict.blocking();
    let mut report = json!({
        "state": if verdict.new.is_empty() && !blocking {"PASS"} else {"BLOCKED"},
        "enforceable": !blocking,
        "enforcement": if verdict.strict {"strict"} else {"ratchet"},
        "contract_diagnostics": verdict.diagnostics,
        "exceptions_ignored": verdict.ignored,
        "exceptions_stale": verdict.stale
    });
    let mut truncated = false;
    for (key, rows) in [
        ("new", verdict.new),
        ("existing", verdict.existing),
        ("excepted", verdict.excepted),
        ("warnings", verdict.warnings),
    ] {
        truncated |= page(&mut report, key, rows, limit);
    }
    let fixed = verdict.fixed.into_iter().map(|row| json!(row)).collect();
    truncated |= page(&mut report, "fixed", fixed, limit);
    report["truncated"] = json!(truncated);
    Ok(report)
}

/// Keeps the first `limit` rows of a list (all of them for 0) beside its total.
fn page(report: &mut Value, key: &str, mut rows: Vec<Value>, limit: u64) -> bool {
    let total = rows.len();
    if limit > 0 {
        rows.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
    }
    let cut = rows.len() < total;
    report[key] = json!(rows);
    report[format!("{key}_total").as_str()] = json!(total);
    cut
}

fn all_violations(state: &RepositoryState, value: &Value) -> Result<Vec<Value>, String> {
    let mut violations = rules::dependency_violations(state, value);
    violations.extend(budgets::violations(state, value)?);
    violations.sort_by(|left, right| {
        left["fingerprint"]
            .as_str()
            .cmp(&right["fingerprint"].as_str())
    });
    Ok(violations)
}
