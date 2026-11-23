//! The declared target-architecture contract: loading, the component lookups
//! every evaluator shares, and what keeps a contract from being enforced.

mod coverage;
mod paths;
mod rows;
mod shape;
mod starter;

use crate::engine::RepositoryState;
use blazingly_json::{Value, json};

pub(super) use coverage::diagnostics;
pub(super) use rows::{brief, present_edge, present_node, rule_stub};
pub(super) use shape::validate;
pub(super) use starter::{is_code, starter};

/// Loads `.weavatrix/architecture.json` with its component paths normalised.
pub(crate) fn load_optional(state: &RepositoryState) -> Result<Option<Value>, String> {
    const PATH: &str = ".weavatrix/architecture.json";
    let Some(file) = state.evidence().file(PATH) else {
        return state.evidence().exclusion(PATH).map_or(Ok(None), |item| {
            Err(format!("{PATH}: input capture excluded {}", item.reason))
        });
    };
    // Windows editors save JSON with a UTF-8 BOM; it is encoding metadata,
    // not a JSON value.
    let bytes = file
        .bytes
        .strip_prefix(b"\xEF\xBB\xBF")
        .unwrap_or(&file.bytes);
    let value: Value =
        blazingly_json::from_slice(bytes).map_err(|error| format!("invalid contract: {error}"))?;
    parsed(value).map(Some)
}

/// A contract read from somewhere other than the repository, such as a
/// candidate passed for preview, with the same normalisation.
pub(super) fn parsed(mut value: Value) -> Result<Value, String> {
    if value.get("components").and_then(Value::as_array).is_none() {
        return Err("architecture contract has no components".to_owned());
    }
    paths::normalize(&mut value);
    Ok(value)
}

pub(super) fn remediation() -> Value {
    json!({
        "offline_path": ".weavatrix/architecture.json",
        "next_tool": "verify_architecture"
    })
}

pub(super) fn not_configured(state: &RepositoryState, reason: &str) -> Value {
    json!({
        "state": "NOT_CONFIGURED",
        "reason": reason,
        "starter": starter(state),
        "remediation": remediation(),
        "write": "NONE"
    })
}

pub(super) fn rules_for_file<'contract>(
    value: &'contract Value,
    file: &str,
) -> Vec<&'contract Value> {
    let Some(component) = component_for(value, file) else {
        return Vec::new();
    };
    value
        .get("dependencyRules")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|rule| {
            list_contains(rule.get("from"), component) || list_contains(rule.get("to"), component)
        })
        .collect()
}

/// The component whose longest declared prefix selects `file`.
pub(super) fn component_for<'contract>(
    value: &'contract Value,
    file: &str,
) -> Option<&'contract str> {
    value
        .get("components")?
        .as_array()?
        .iter()
        .filter_map(|component| {
            let id = component.get("id")?.as_str()?;
            let longest = component
                .get("paths")?
                .as_array()?
                .iter()
                .filter_map(Value::as_str)
                .filter(|path| paths::covers(path, file))
                .map(str::len)
                .max()?;
            Some((longest, id))
        })
        .max_by_key(|(length, _)| *length)
        .map(|(_, id)| id)
}

pub(crate) fn components_for<'contract>(
    value: &'contract Value,
    file: &str,
) -> Vec<&'contract str> {
    value
        .get("components")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|component| {
            let id = component.get("id")?.as_str()?;
            component
                .get("paths")?
                .as_array()?
                .iter()
                .filter_map(Value::as_str)
                .any(|path| paths::covers(path, file))
                .then_some(id)
        })
        .collect()
}

pub(super) fn list_contains(value: Option<&Value>, expected: &str) -> bool {
    value
        .and_then(Value::as_array)
        .is_some_and(|values| values.iter().any(|value| value.as_str() == Some(expected)))
}
