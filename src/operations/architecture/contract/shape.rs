//! Shape validation for components and component rules.
//!
//! The vocabulary checks in `rules` and `policy_selectors` reject values the
//! engine cannot evaluate. These checks reject structure it cannot evaluate: a
//! missing or empty `kinds`, `from` written as a string, a rule that names a
//! component nobody declared. Each of those would otherwise select nothing
//! and let the verification pass.

use super::paths;
use blazingly_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const COMPONENT_KEYS: &[&str] = &["id", "name", "paths", "description", "comment"];
const ENFORCEMENT: &[&str] = &["ratchet", "strict"];
const SELECTOR_KEYS: &[&str] = &["fromPath", "fromPathNot", "toPath", "toPathNot"];

pub(in crate::operations::architecture) fn validate(contract: &Value) -> Result<(), String> {
    if let Some(mode) = contract.get("enforcement")
        && !mode
            .as_str()
            .is_some_and(|mode| ENFORCEMENT.contains(&mode))
    {
        return Err(format!(
            "architecture contract enforcement must be one of {}; found {mode}",
            ENFORCEMENT.join(", ")
        ));
    }
    if contract
        .get("exceptions")
        .is_some_and(|value| !value.is_array())
    {
        return Err("architecture contract exceptions must be an array".to_owned());
    }
    if contract
        .pointer("/ratchet/baseline/fingerprints")
        .is_some_and(|value| strings(Some(value)).is_none())
    {
        return Err(
            "architecture contract ratchet.baseline.fingerprints must be an array of fingerprint strings"
                .to_owned(),
        );
    }
    let ids = components(contract)?;
    rules(contract, &ids)
}

fn components(contract: &Value) -> Result<BTreeSet<String>, String> {
    let mut failures = Vec::new();
    let mut ids = BTreeSet::new();
    let mut owners = BTreeMap::<String, String>::new();
    let declared = contract["components"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    for (index, component) in declared.iter().enumerate() {
        let Some(object) = component.as_object() else {
            failures.push(format!("components[{index}] must be an object"));
            continue;
        };
        let Some(id) = object
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.trim().is_empty())
        else {
            failures.push(format!("components[{index}].id must be a non-empty string"));
            continue;
        };
        if !ids.insert(id.to_owned()) {
            failures.push(format!("component id `{id}` is declared more than once"));
        }
        for key in object
            .keys()
            .filter(|key| !COMPONENT_KEYS.contains(&key.as_str()))
        {
            failures.push(format!(
                "component `{id}` carries `{key}`, which this engine does not evaluate"
            ));
        }
        let Some(declared_paths) = object
            .get("paths")
            .and_then(Value::as_array)
            .filter(|paths| !paths.is_empty())
        else {
            failures.push(format!(
                "component `{id}`.paths must be a non-empty array of path strings"
            ));
            continue;
        };
        for path in declared_paths {
            let Some(path) = path.as_str() else {
                failures.push(format!(
                    "component `{id}`.paths holds a non-string entry {path}"
                ));
                continue;
            };
            if let Some(reason) = paths::problem(path) {
                failures.push(format!("component `{id}` path `{path}` {reason}"));
            } else if let Some(owner) = owners.insert(path.to_owned(), id.to_owned())
                && owner != id
            {
                failures.push(format!(
                    "path `{path}` is declared by both `{owner}` and `{id}`"
                ));
            }
        }
    }
    reject(&failures)?;
    Ok(ids)
}

fn rules(contract: &Value, components: &BTreeSet<String>) -> Result<(), String> {
    let Some(rules) = contract.get("dependencyRules") else {
        return Ok(());
    };
    let Some(rules) = rules.as_array() else {
        return Err(
            "architecture contract dependencyRules must be an array of rule objects".to_owned(),
        );
    };
    let mut failures = Vec::new();
    let mut seen = BTreeSet::new();
    for (index, rule) in rules.iter().enumerate() {
        let Some(id) = rule
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.trim().is_empty())
        else {
            failures.push(format!(
                "dependencyRules[{index}].id must be a non-empty string"
            ));
            continue;
        };
        if !seen.insert(id) {
            failures.push(format!("rule id `{id}` is declared more than once"));
        }
        match strings(rule.get("kinds")) {
            Some(kinds) if !kinds.is_empty() => {}
            _ => failures.push(format!(
                "rule `{id}`.kinds must be a non-empty array of kind names"
            )),
        }
        if SELECTOR_KEYS.iter().any(|key| rule.get(*key).is_some()) {
            continue;
        }
        sides(rule, id, components, &mut failures);
    }
    reject(&failures)
}

/// `from` and `to` of a component rule: arrays of declared component ids.
fn sides(rule: &Value, id: &str, components: &BTreeSet<String>, failures: &mut Vec<String>) {
    let action = rule["action"].as_str().unwrap_or_default();
    let only_unresolved = strings(rule.get("kinds")).is_some_and(|kinds| kinds == ["unresolved"]);
    for (key, required, may_be_empty) in [
        ("from", true, false),
        ("to", !only_unresolved, action == "allow_only"),
    ] {
        let Some(value) = rule.get(key) else {
            if required {
                failures.push(format!(
                    "rule `{id}` needs `{key}`: an array of component ids"
                ));
            }
            continue;
        };
        let Some(names) = strings(Some(value)) else {
            failures.push(format!(
                "rule `{id}`.{key} must be an array of component id strings"
            ));
            continue;
        };
        if names.is_empty() && !may_be_empty {
            failures.push(format!(
                "rule `{id}`.{key} must name at least one component"
            ));
        }
        for name in names.iter().filter(|name| !components.contains(**name)) {
            failures.push(format!(
                "rule `{id}`.{key} names `{name}`, which no component declares"
            ));
        }
    }
}

fn strings(value: Option<&Value>) -> Option<Vec<&str>> {
    value?.as_array()?.iter().map(Value::as_str).collect()
}

fn reject(failures: &[String]) -> Result<(), String> {
    if failures.is_empty() {
        return Ok(());
    }
    Err(format!(
        "architecture contract cannot be evaluated: {}. Rules are rejected rather than skipped, \
         because a rule that matches nothing would report a passing verification.",
        failures.join("; ")
    ))
}
