//! Literal checks inside the package scripts a run step names. Every
//! `npm run X` of the step, `&&` chains included, is followed one level.

use super::local::ScriptInvocation;
use crate::operations::ci::read;
use blazingly_json::{Value, json};
use std::path::{Component, Path};

/// Where a nested check applies: never where its invoking step does not,
/// and undetermined where it does, because the nested body's own shell
/// control flow is not evaluated.
pub(super) fn nested_applicability(invocation: &ScriptInvocation<'_>) -> &'static str {
    match super::applicability(
        invocation.workflow,
        invocation.job,
        invocation.step,
        invocation.scenario,
    ) {
        "APPLIES_LOCALLY" => "UNDETERMINED",
        parent => parent,
    }
}

pub(super) fn inspect(invocation: &mut ScriptInvocation<'_>, command: &str) {
    let scripts = script_names(command);
    if scripts.is_empty() {
        return;
    }
    let id = invocation.id;
    let package_path = invocation.working.map_or_else(
        || "package.json".to_owned(),
        |working| format!("{}/package.json", working.trim_end_matches('/')),
    );
    if package_path.contains("${{")
        || !Path::new(&package_path)
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
    {
        let note = format!("{id}: dynamic or escaping package script scope");
        invocation.unresolved.push(note);
        return;
    }
    let Some(package) = read::captured_path(invocation.state, &package_path) else {
        let note = format!("{id}: package.json unavailable");
        invocation.unresolved.push(note);
        return;
    };
    let Ok(value) = blazingly_json::from_slice::<Value>(&package.bytes) else {
        let note = format!("{id}: package.json could not be parsed");
        invocation.unresolved.push(note);
        return;
    };
    let applicability = nested_applicability(invocation);
    let mut ordinal = 0_usize;
    for script_name in scripts {
        let pointer = format!(
            "/scripts/{}",
            script_name.replace('~', "~0").replace('/', "~1")
        );
        let Some(body) = value.pointer(&pointer).and_then(Value::as_str) else {
            let note = format!("{id}: npm script {script_name} target unavailable");
            invocation.unresolved.push(note);
            continue;
        };
        let nested = super::super::workflow::Step {
            index: 0,
            name: None,
            command: Some(body.to_owned()),
            uses: None,
            condition: None,
            continue_on_error: None,
            working_directory: None,
            with: None,
        };
        for found in
            super::recognize::in_step(Some((invocation.build, invocation.working)), &nested)
        {
            ordinal += 1;
            invocation.restrictions.push(json!({
                "id": format!("{id}/npm/{}/{ordinal}", found.kind),
                "kind": found.kind,
                "declared": true,
                "detail": found.detail,
                "target": found.target,
                "target_resolved": found.target_exists,
                "target_kinds": found.target_kinds,
                "package": found.package,
                "manifest_path": found.manifest_path,
                "recognition": "LITERAL_PACKAGE_SCRIPT",
                "source": {"path": package.path, "content_digest": package.digest,
                           "script": script_name},
                "invoked_from": {"path": invocation.workflow.path,
                                 "job": invocation.job.id, "step": invocation.step.index},
                "applicability": applicability,
                "execution": "NOT_OBSERVED",
                "failure_effect": "UNDETERMINED",
                "remote_enforcement": "NOT_OBSERVED"
            }));
        }
    }
    let note = format!("{id}: package script shell control flow not evaluated");
    invocation.unresolved.push(note);
}

/// Every package script the step runs, in order, once each.
fn script_names(command: &str) -> Vec<&str> {
    let mut names = Vec::new();
    for segment in command.lines().flat_map(super::shell::segments) {
        let words = segment.split_whitespace().collect::<Vec<_>>();
        let name = match words.as_slice() {
            ["npm" | "npm.cmd" | "pnpm" | "yarn", "run", name, ..] => *name,
            ["npm" | "npm.cmd" | "pnpm" | "yarn", "test", ..] => "test",
            _ => continue,
        };
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}
