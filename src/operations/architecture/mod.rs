mod budgets;
mod capabilities;
pub(crate) mod contract;
mod exceptions;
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
use crate::operations::{arg_str, optional_bool, optional_str};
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
            "contract_diagnostics": review(state, &value),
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

/// What keeps a loaded contract from being enforced, without evaluating it.
fn review(state: &RepositoryState, value: &Value) -> Vec<Value> {
    match verdict::validate(value) {
        Ok(()) => contract::diagnostics(state, value),
        Err(message) => {
            vec![json!({"code": "invalid_contract", "severity": "error", "message": message})]
        }
    }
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
    // Flags of the wrong type are refused rather than read as false.
    optional_bool(args, "include_tests")?;
    optional_bool(args, "include_classified")?;
    let Some(value) = contract::load_optional(state)? else {
        let unclaimed = capabilities::verify(state, &json!({}), args).unmapped;
        let (unmapped, unmapped_total) = capabilities::trimmed(unclaimed, limit);
        let (starter, total) = capabilities::trimmed(capabilities::starter(state, args), limit);
        return Ok(json!({
            "state": "NOT_CONFIGURED",
            "enforceable": false,
            "served": [],
            "drifted": [],
            "orphaned": [],
            "unmapped": unmapped,
            "unmapped_total": unmapped_total,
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
    verdict::explain(state, args)
}

pub fn propose_exception(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    verdict::propose_exception(state, args)
}
