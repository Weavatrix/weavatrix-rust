use super::super::action::{self, Action};
use super::super::workflow::{Job, Step, Workflow};
use super::gates::Env;
use crate::engine::RepositoryState;
use crate::operations::ci::read;
use blazingly_json::{Value, json};
use std::path::{Component, Path};

pub(super) struct ProjectionContext<'a> {
    pub state: &'a RepositoryState,
    pub scenario: &'a super::scenario::Scenario,
    pub build: &'a crate::operations::build::BuildModel,
}

pub(super) struct ActionInvocation<'a> {
    pub build: &'a crate::operations::build::BuildModel,
    pub actions: &'a [Action],
    pub workflow: &'a Workflow,
    pub job: &'a Job,
    pub step: &'a Step,
    pub id: &'a str,
    pub scenario: &'a super::scenario::Scenario,
    /// The invoking step's environment, workflow and job `env:` included.
    pub env: &'a Env,
    pub restrictions: &'a mut Vec<Value>,
    pub unresolved: &'a mut Vec<String>,
}

pub(super) fn inspect_action(invocation: &mut ActionInvocation<'_>) {
    let Some(reference) = invocation.step.uses.as_deref() else {
        return;
    };
    if !reference.starts_with("./") {
        let note = format!("{}: remote action body not available", invocation.id);
        invocation.unresolved.push(note);
        return;
    }
    let Some(base) = action::local_path(reference) else {
        invocation
            .unresolved
            .push(format!("{}: invalid local action reference", invocation.id));
        return;
    };
    let action = invocation.actions.iter().find(|action| {
        action.path == format!("{base}/action.yml") || action.path == format!("{base}/action.yaml")
    });
    let Some(action) = action else {
        invocation
            .unresolved
            .push(format!("{}: local action body unavailable", invocation.id));
        return;
    };
    for nested in &action.steps {
        if nested.uses.is_some() {
            invocation.unresolved.push(format!(
                "{}: nested action body not analyzed",
                invocation.id
            ));
        }
        let checks =
            super::recognize::in_step(Some((invocation.build, None)), invocation.env, nested);
        for (ordinal, found) in checks.into_iter().enumerate() {
            let parent_applies = super::applicability(
                invocation.workflow,
                invocation.job,
                invocation.step,
                invocation.scenario,
            );
            let applicable = if parent_applies == "APPLIES_LOCALLY"
                && nested
                    .condition
                    .as_deref()
                    .is_none_or(|value| value == "true")
            {
                "APPLIES_LOCALLY"
            } else {
                "UNDETERMINED"
            };
            let effect =
                match super::output::continue_on_error_class(nested.continue_on_error.as_deref()) {
                    "TRUE" => "SOFTENED",
                    "EXPRESSION" => "UNDETERMINED",
                    _ => super::failure_effect(invocation.job, invocation.step),
                };
            let span =
                crate::model::evidence::raw_byte_span(&action.bytes, found.source_text.as_bytes());
            invocation.restrictions.push(json!({
                "id": format!("{}/action/{}/{}/{}", invocation.id, nested.index, found.kind, ordinal + 1),
                "kind": found.kind,
                "declared": true,
                "detail": found.detail,
                "target": found.target,
                "target_resolved": found.target_exists,
                "target_kinds": found.target_kinds,
                "package": found.package,
                "manifest_path": found.manifest_path,
                "recognition": found.reliability,
                "source": {"path": action.path, "content_digest": action.digest,
                           "step": nested.index, "byte_span": span},
                "invoked_from": {"path": invocation.workflow.path,
                                 "job": invocation.job.id, "step": invocation.step.index},
                "applicability": applicable,
                "execution": "NOT_OBSERVED",
                "failure_effect": effect,
                "remote_enforcement": "NOT_OBSERVED"
            }));
        }
    }
}

pub(super) struct ScriptInvocation<'a> {
    pub state: &'a RepositoryState,
    pub build: &'a crate::operations::build::BuildModel,
    pub workflow: &'a Workflow,
    pub job: &'a Job,
    pub step: &'a Step,
    pub working: Option<&'a str>,
    pub id: &'a str,
    pub scenario: &'a super::scenario::Scenario,
    /// The step's environment, which a helper or package script inherits.
    pub env: &'a Env,
    pub restrictions: &'a mut Vec<Value>,
    pub unresolved: &'a mut Vec<String>,
}

pub(super) fn inspect_script(invocation: &mut ScriptInvocation<'_>) {
    let Some(command) = invocation.step.command.as_deref() else {
        return;
    };
    super::npm::inspect(invocation, command);
    let applicability = super::npm::nested_applicability(invocation);
    for line in command.lines().map(str::trim) {
        let words = line.split_whitespace().collect::<Vec<_>>();
        let path = match words.as_slice() {
            [path, ..] if path.starts_with("./scripts/") => path.strip_prefix("./"),
            ["bash" | "sh", path, ..] | ["pwsh", "-File", path, ..]
                if path.starts_with("scripts/") =>
            {
                Some(*path)
            }
            _ => None,
        };
        let Some(path) = path else { continue };
        let relative = invocation
            .working
            .map_or_else(|| path.to_owned(), |working| format!("{working}/{path}"));
        if relative.contains("${{")
            || !Path::new(&relative)
                .components()
                .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
        {
            invocation.unresolved.push(format!(
                "{}: dynamic or escaping helper path",
                invocation.id
            ));
            continue;
        }
        let Some(script) = read::captured_path(invocation.state, &relative) else {
            invocation
                .unresolved
                .push(format!("{}: helper script unavailable", invocation.id));
            continue;
        };
        let Ok(body) = String::from_utf8(script.bytes.clone()) else {
            invocation
                .unresolved
                .push(format!("{}: helper script is not UTF-8", invocation.id));
            continue;
        };
        let nested = Step {
            command: Some(body),
            ..Step::default()
        };
        let build = Some((invocation.build, invocation.working));
        let checks = super::recognize::in_step(build, invocation.env, &nested);
        for (ordinal, found) in checks.into_iter().enumerate() {
            let span =
                crate::model::evidence::raw_byte_span(&script.bytes, found.source_text.as_bytes());
            invocation.restrictions.push(json!({
                "id": format!("{}/script/{}/{}", invocation.id, found.kind, ordinal + 1),
                "kind": found.kind,
                "declared": true,
                "detail": found.detail,
                "target": found.target,
                "target_resolved": found.target_exists,
                "target_kinds": found.target_kinds,
                "package": found.package,
                "manifest_path": found.manifest_path,
                "recognition": "LITERAL_HELPER_LINE",
                "source": {"path": script.path, "content_digest": script.digest,
                           "byte_span": span},
                "invoked_from": {"path": invocation.workflow.path,
                                 "job": invocation.job.id, "step": invocation.step.index},
                "applicability": applicability,
                "execution": "NOT_OBSERVED",
                "failure_effect": "UNDETERMINED",
                "remote_enforcement": "NOT_OBSERVED"
            }));
        }
        invocation.unresolved.push(format!(
            "{}: helper control flow and shell exit behavior not evaluated",
            invocation.id
        ));
    }
}
