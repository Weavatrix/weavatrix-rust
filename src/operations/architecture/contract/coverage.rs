//! What a well-formed contract still cannot enforce on this revision.
//!
//! A component that selects no file leaves every rule naming it with nothing
//! to select, and a top-level section this engine does not read is a promise
//! nothing checks. Neither is a malformed contract, so neither is an error;
//! both are diagnostics. Severity `error` keeps the verification from
//! passing; `warn` is reported beside a verdict it does not change.

use super::{component_for, paths};
use crate::engine::RepositoryState;
use blazingly_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use weavatrix_graph::NodeKind;

/// Top-level sections the engine evaluates or treats as descriptive metadata.
const SECTIONS: &[&str] = &[
    "$schema",
    "architectureContractV",
    "name",
    "description",
    "comment",
    "style",
    "enforcement",
    "components",
    "dependencyRules",
    "budgets",
    "exceptions",
    "ratchet",
    "capabilities",
];

pub(in crate::operations::architecture) fn diagnostics(
    state: &RepositoryState,
    contract: &Value,
) -> Vec<Value> {
    let mut rows = Vec::new();
    if let Some(object) = contract.as_object() {
        for key in object
            .keys()
            .filter(|key| !SECTIONS.contains(&key.as_str()))
        {
            rows.push(json!({
                "code": "unevaluated_section",
                "severity": "error",
                "section": key,
                "message": format!(
                    "the contract declares `{key}`, which this engine does not evaluate; \
                     remove it or the verification cannot pass"
                )
            }));
        }
    }
    let files = state
        .graph()
        .nodes()
        .iter()
        .filter(|node| node.kind == NodeKind::File)
        .map(|node| node.label.as_str())
        .collect::<Vec<_>>();
    let mut selected = BTreeMap::<&str, usize>::new();
    for file in &files {
        if let Some(id) = component_for(contract, file) {
            *selected.entry(id).or_default() += 1;
        }
    }
    let referenced = referenced(contract);
    for component in contract["components"].as_array().into_iter().flatten() {
        let Some(id) = component["id"].as_str() else {
            continue;
        };
        if selected.contains_key(id) {
            continue;
        }
        rows.push(empty_component(component, id, &files, referenced.get(id)));
    }
    rows.extend(unscanned_directories(state, contract));
    rows
}

/// Directories inside a component that the scan policy keeps out of the
/// graph, such as a nested `vendor/` or `node_modules/`. Their files are never
/// checked against the contract, so the verdict says so instead of passing
/// over them in silence. A directory the repository's own ignore files
/// exclude is its visible choice and is not listed.
fn unscanned_directories(state: &RepositoryState, contract: &Value) -> Vec<Value> {
    let declared = contract["components"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|component| {
            let id = component["id"].as_str()?;
            let paths = component["paths"].as_array()?;
            Some((
                id,
                paths.iter().filter_map(Value::as_str).collect::<Vec<_>>(),
            ))
        })
        .collect::<Vec<_>>();
    let mut rows = Vec::new();
    for directory in &state.scan_exclusions().directories {
        let owners = declared
            .iter()
            .filter(|(_, paths)| {
                paths.iter().any(|path| {
                    paths::covers(path, &directory.path) || paths::covers(&directory.path, path)
                })
            })
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        if owners.is_empty() {
            continue;
        }
        rows.push(json!({
            "code": "component_files_not_scanned",
            "severity": "warn",
            "components": owners,
            "path": directory.path,
            "reason": directory.reason,
            "candidate_files": directory.candidate_files,
            "message": format!(
                "{} holds {} source file(s) inside component `{}`, but the scan policy \
                 excludes it ({}); no dependency, budget or cycle in it is checked",
                directory.path,
                directory.candidate_files,
                owners.join("`, `"),
                directory.reason
            )
        }));
    }
    rows
}

fn empty_component(
    component: &Value,
    id: &str,
    files: &[&str],
    rules: Option<&BTreeSet<String>>,
) -> Value {
    let paths = component["paths"].clone();
    let suggestions = paths
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter_map(|path| differently_cased(path, files))
        .collect::<BTreeSet<_>>();
    let mut row = json!({
        "code": "component_matches_no_file",
        "component": id,
        "paths": paths,
    });
    let (severity, consequence) = match rules {
        Some(rules) => (
            "error",
            format!(
                "rules {} cannot select its files",
                rules.iter().cloned().collect::<Vec<_>>().join(", ")
            ),
        ),
        None => ("warn", "no rule names it".to_owned()),
    };
    if let Some(object) = row.as_object_mut() {
        object.insert("severity".to_owned(), json!(severity));
        object.insert(
            "message".to_owned(),
            json!(format!(
                "component `{id}` selects no file in this revision; {consequence}"
            )),
        );
        object.insert(
            "rules".to_owned(),
            json!(rules.map(|rules| rules.iter().collect::<Vec<_>>())),
        );
        if !suggestions.is_empty() {
            object.insert("did_you_mean".to_owned(), json!(suggestions));
        }
    }
    row
}

/// Component id to the ids of the component rules that name it.
fn referenced(contract: &Value) -> BTreeMap<String, BTreeSet<String>> {
    let mut names = BTreeMap::<String, BTreeSet<String>>::new();
    for rule in contract["dependencyRules"].as_array().into_iter().flatten() {
        let id = rule["id"].as_str().unwrap_or_default();
        for side in ["from", "to"] {
            for component in rule[side]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                names
                    .entry(component.to_owned())
                    .or_default()
                    .insert(id.to_owned());
            }
        }
    }
    names
}

/// The prefix as the repository spells it, when only the letter case differs.
fn differently_cased(path: &str, files: &[&str]) -> Option<String> {
    let wanted = path.to_ascii_lowercase();
    files.iter().find_map(|file| {
        let head = file.get(..path.len())?;
        let rest = &file[path.len()..];
        (head.to_ascii_lowercase() == wanted && (rest.is_empty() || rest.starts_with('/')))
            .then(|| head.to_owned())
    })
}
