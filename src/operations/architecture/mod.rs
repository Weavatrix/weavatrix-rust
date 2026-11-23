mod budgets;
mod capabilities;
pub(crate) mod contract;
mod observed;
mod path_pattern;
mod policy_diagnostics;
mod policy_reachability;
mod policy_selectors;
mod policy_templates;
mod rules;
pub(in crate::operations) mod source_metrics;
mod verdict;

use crate::engine::RepositoryState;
use crate::operations::{arg_str, optional_str};
use blazingly_json::{Value, json};
pub use verdict::verify;

pub fn contract(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    match optional_str(args, "action")? {
        None | Some("preview") => {}
        Some("approve") => {
            return Err("read-only MCP never writes architecture contracts".to_owned());
        }
        Some(other) => return Err(format!("action must be preview, not {other:?}")),
    }
    if let Some(candidate) = args.get("candidate_contract") {
        if arg_str(args, "action").ok() != Some("preview") {
            return Err("candidate_contract is read only with action preview".to_owned());
        }
        let report = verdict::preview_candidate(state, candidate)?;
        return Ok(observed::attach(state, report));
    }
    let report = match contract::load_optional(state)? {
        Some(value) => json!({
            "state": "CONFIGURED",
            "source": ".weavatrix/architecture.json",
            "contract": value
        }),
        None if arg_str(args, "action").ok() == Some("preview") => json!({
            "state": "PREVIEW",
            "source": "derived graph folders",
            "contract": contract::starter(state),
            "warning": "no active architecture contract",
            "write": "NONE"
        }),
        None => contract::not_configured(
            state,
            "Save the starter as .weavatrix/architecture.json, review it, then verify.",
        ),
    };
    Ok(observed::attach(state, report))
}

pub fn inventory(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    observed::report(state, args)
}

pub(crate) fn structural_memberships(state: &RepositoryState) -> Vec<(String, String)> {
    observed::memberships(state)
}

pub fn prepare(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    let files = args
        .get("files")
        .and_then(Value::as_array)
        .ok_or_else(|| "files must be an array".to_owned())?;
    let Some(value) = contract::load_optional(state)? else {
        return Ok(json!({
            "state": "NOT_CONFIGURED",
            "guidance": "PROVISIONAL_STARTER",
            "enforceable": false,
            "intent": args.get("intent"),
            "files": files,
            "starter": contract::starter(state),
            "remediation": contract::remediation(),
            "write": "NONE"
        }));
    };
    // A backslash, `./`, or absolute spelling of a repository file names the
    // same component; a path outside the repository is an error, not null.
    let selected = files
        .iter()
        .map(|file| {
            let raw = file
                .as_str()
                .ok_or_else(|| "files must contain only strings".to_owned())?;
            let file = crate::operations::repository_path(state.root(), "file", raw)?;
            Ok(json!({
                "file": file,
                "component": contract::component_for(&value, &file),
                "rules": contract::rules_for_file(&value, &file)
            }))
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(json!({
        "intent": args.get("intent"),
        "files": selected,
        "contract": ".weavatrix/architecture.json"
    }))
}

/// Resolves every declared capability against the endpoints this revision
/// exposes, in both directions: a claim with no evidence behind it, and
/// evidence no claim covers.
pub fn verify_capabilities(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    let limit = crate::operations::optional_u64(args, "max_results")?
        .unwrap_or(capabilities::DEFAULT_MAX_RESULTS);
    let Some(value) = contract::load_optional(state)? else {
        let (starter, total) = capabilities::trimmed(capabilities::starter(state, args), limit);
        return Ok(json!({
            "state": "NOT_CONFIGURED",
            "enforceable": false,
            "served": [],
            "drifted": [],
            "orphaned": [],
            "unmapped": [],
            "unmapped_total": total,
            "starter": {"capabilities": starter, "capabilities_total": total},
            "remediation": contract::remediation(),
            "write": "NONE"
        }));
    };
    let Some(declared) = capabilities::declared(&value) else {
        let (unmapped, total) =
            capabilities::trimmed(capabilities::verify(state, &value, args).unmapped, limit);
        let (starter, _) = capabilities::trimmed(capabilities::starter(state, args), limit);
        return Ok(json!({
            "state": "NOT_DECLARED",
            "enforceable": false,
            "reason": "the architecture contract has no `capabilities` section",
            "served": [],
            "drifted": [],
            "orphaned": [],
            "unmapped": unmapped,
            "unmapped_total": total,
            "starter": {"capabilities": starter, "capabilities_total": total},
            "contract": ".weavatrix/architecture.json",
            "write": "NONE"
        }));
    };
    let declared = declared.len();
    capabilities::validate(&value)?;
    let report = capabilities::verify(state, &value, args);
    let blocked = report.blocked();
    let (unmapped, unmapped_total) = capabilities::trimmed(report.unmapped, limit);
    Ok(json!({
        "state": if blocked {"BLOCKED"} else {"PASS"},
        "enforceable": true,
        "declared": declared,
        "served": report.served,
        "drifted": report.drifted,
        "orphaned": report.orphaned,
        "unmapped": unmapped,
        "unmapped_total": unmapped_total,
        "contract": ".weavatrix/architecture.json"
    }))
}

pub fn explain(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    let value = match configured_contract(
        state,
        "Create and verify an architecture contract before explaining violations.",
    )? {
        LoadedContract::Configured(value) => value,
        LoadedContract::NotConfigured(response) => return Ok(response),
    };
    let fingerprint = arg_str(args, "fingerprint")?;
    let Some(violation) = active_violation(state, &value, fingerprint)? else {
        return Ok(json!({
            "state": "NOT_FOUND",
            "fingerprint": fingerprint,
            "reason": "the fingerprint is not an active architecture violation"
        }));
    };
    Ok(
        json!({"state": "EXPLAINED", "fingerprint": fingerprint, "violation": contract::brief(&violation), "contract": ".weavatrix/architecture.json"}),
    )
}

pub fn propose_exception(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    let value = match configured_contract(
        state,
        "Create and verify an architecture contract before proposing exceptions.",
    )? {
        LoadedContract::Configured(value) => value,
        LoadedContract::NotConfigured(response) => return Ok(response),
    };
    let fingerprint = arg_str(args, "fingerprint")?;
    let reason = arg_str(args, "reason")?;
    let Some(violation) = active_violation(state, &value, fingerprint)? else {
        return Ok(json!({
            "state": "NOT_FOUND",
            "fingerprint": fingerprint,
            "reason": "only an active architecture violation can be proposed as an exception"
        }));
    };
    Ok(json!({
        "state": "PROPOSAL_ONLY",
        "proposal": {
            "fingerprint": fingerprint,
            "reason": reason,
            "expires": args.get("expires"),
            "violation": contract::brief(&violation)
        },
        "write": "NONE"
    }))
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

fn active_violation(
    state: &RepositoryState,
    value: &Value,
    fingerprint: &str,
) -> Result<Option<Value>, String> {
    Ok(all_violations(state, value)?
        .into_iter()
        .find(|item| item["fingerprint"] == fingerprint))
}

enum LoadedContract {
    Configured(Value),
    NotConfigured(Value),
}

fn configured_contract(state: &RepositoryState, reason: &str) -> Result<LoadedContract, String> {
    Ok(match contract::load_optional(state)? {
        Some(value) => LoadedContract::Configured(value),
        None => LoadedContract::NotConfigured(contract::not_configured(state, reason)),
    })
}
