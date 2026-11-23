mod budget;
mod filters;
mod gates;
mod local;
mod npm;
mod output;
mod recognize;
mod scenario;
mod shell;
use super::action;
use super::workflow::{self, Job, Step, Workflow};
use crate::operations::{optional_str, optional_u64};
use blazingly_json::{Value, json};
use filters::applicability;
use gates::Env;
pub(super) use output::explain;
use output::{failure_effect, failure_effect_for, job_summary, permissions, step_summary};
use std::collections::{BTreeMap, BTreeSet};
pub(super) fn report(
    state: &crate::engine::RepositoryState,
    args: &Value,
) -> Result<Value, String> {
    crate::operations::reject_unknown_arguments(
        "ci_restrictions",
        args,
        &["scope", "scenario", "max_results", "token_budget"],
    )?;
    let scenario = scenario::Scenario::parse(args)?;
    let scope = optional_str(args, "scope")?;
    let max = optional_u64(args, "max_results")?.unwrap_or(100).min(500) as usize;
    let collection = workflow::collect(state);
    let build = crate::operations::build::model(state);
    let mut restrictions = Vec::new();
    let mut workflows = Vec::new();
    let mut unresolved = collection.unresolved;
    let selected = collection
        .workflows
        .iter()
        .filter(|workflow| scope.is_none_or(|scope| workflow.path.contains(scope)))
        .collect::<Vec<_>>();
    for workflow in &selected {
        workflows.push(project_workflow(
            workflow,
            &collection.actions,
            &collection.workflows,
            &local::ProjectionContext {
                state,
                scenario: &scenario,
                build: &build,
            },
            &mut restrictions,
            &mut unresolved,
        ));
    }
    let cited = cited_paths(&selected, &mut restrictions);
    let total = restrictions.len();
    restrictions.truncate(max);
    let status = if scope.is_some() && selected.is_empty() {
        "NOT_FOUND"
    } else if unresolved.is_empty() {
        "COMPLETE"
    } else {
        "INCOMPLETE"
    };
    let mut result = json!({
        "status": status,
        "model": "local declared workflow and literal checker evidence",
        "workflows": workflows,
        "restrictions": restrictions,
        "restrictions_total": total,
        "truncated": total > max,
        "unresolved": unresolved,
        "remote_enforcement": "NOT_OBSERVED",
        "execution": "NOT_OBSERVED"
    });
    if let Some(scope) = scope {
        budget::scope_echo(&mut result, scope, selected.len(), &collection.workflows);
    }
    super::attach_inventory(state, &collection.inventory, &mut result);
    budget::cite_config_inputs(&mut result, &cited);
    if args.get("max_results").is_some() {
        budget::page_side_channels(&mut result, max);
    }
    budget::apply(&mut result, args)?;
    Ok(result)
}

/// The files the answer cites: the selected workflows and every
/// restriction's source. An empty `target_kinds` says nothing and is
/// dropped from its row on the way.
fn cited_paths(selected: &[&Workflow], restrictions: &mut [Value]) -> BTreeSet<String> {
    let mut cited = selected
        .iter()
        .map(|workflow| workflow.path.clone())
        .collect::<BTreeSet<_>>();
    for row in restrictions {
        if let Some(path) = row["source"]["path"].as_str() {
            cited.insert(path.to_owned());
        }
        if row["target_kinds"].as_array().is_some_and(Vec::is_empty)
            && let Some(object) = row.as_object_mut()
        {
            object.remove("target_kinds");
        }
    }
    cited
}

fn project_workflow(
    workflow: &Workflow,
    actions: &[action::Action],
    all_workflows: &[Workflow],
    context: &local::ProjectionContext<'_>,
    restrictions: &mut Vec<Value>,
    unresolved: &mut Vec<String>,
) -> Value {
    let mut jobs = Vec::new();
    let mut span_cursor = 0_usize;
    let workflow_env = Env::default().overlay(workflow.env.as_ref());
    for job in &workflow.jobs {
        let scope = StepScope {
            workflow,
            job,
            actions,
            context,
            env: workflow_env.overlay(job.env.as_ref()),
        };
        let mut steps = Vec::new();
        for step in &job.steps {
            steps.push(project_step(
                &scope,
                step,
                &mut span_cursor,
                restrictions,
                unresolved,
            ));
        }
        jobs.push(job_summary(
            workflow,
            job,
            all_workflows,
            unresolved,
            &steps,
        ));
    }
    json!({
        "path": workflow.path,
        "content_digest": workflow.digest,
        "triggers": workflow.triggers,
        "permissions": permissions(workflow.permissions.as_ref()),
        "jobs": jobs
    })
}

/// What every step of one job shares; `env` is the workflow and job
/// `env:` the job's steps inherit.
struct StepScope<'a> {
    workflow: &'a Workflow,
    job: &'a Job,
    actions: &'a [action::Action],
    context: &'a local::ProjectionContext<'a>,
    env: Env,
}

/// One step's literal checks, nested script and action checks, and
/// unknowns. Every run step ends up in restrictions or unresolved.
fn project_step(
    scope: &StepScope<'_>,
    step: &Step,
    span_cursor: &mut usize,
    restrictions: &mut Vec<Value>,
    unresolved: &mut Vec<String>,
) -> Value {
    let (workflow, job, context) = (scope.workflow, scope.job, scope.context);
    let id = format!("{}/{}/{}", workflow.path, job.id, step.index);
    let working = step
        .working_directory
        .as_deref()
        .or(job.working_directory.as_deref())
        .or(workflow.working_directory.as_deref());
    let seen = (restrictions.len(), unresolved.len());
    let invocations = recognize::in_step(Some((context.build, working)), &scope.env, step);
    let mut counts = BTreeMap::<&str, usize>::new();
    let mut spans = BTreeMap::new();
    for found in invocations {
        let sequence = counts.entry(found.kind).or_default();
        *sequence += 1;
        let span = spans
            .entry(found.source_text.clone())
            .or_insert_with(|| command_span(&workflow.bytes, &found.source_text, span_cursor))
            .clone();
        restrictions.push(json!({
            "id": format!("{id}/{}/{}", found.kind, sequence),
            "kind": found.kind,
            "declared": true,
            "detail": found.detail,
            "target": found.target,
            "target_resolved": found.target_exists,
            "target_kinds": found.target_kinds,
            "package": found.package,
            "manifest_path": found.manifest_path,
            "working_directory": working,
            "recognition": found.reliability,
            "source": {"path": workflow.path, "content_digest": workflow.digest,
                       "job": job.id, "step": step.index, "byte_span": span,
                       "span_method": "SEQUENTIAL_LITERAL_MATCH"},
            "applicability": applicability(workflow, job, step, context.scenario),
            "execution": "NOT_OBSERVED",
            "failure_effect": failure_effect_for(job, step, &found),
            "remote_enforcement": "NOT_OBSERVED"
        }));
    }
    let step_env = scope.env.overlay(step.env.as_ref());
    shell::step_unknowns(step, &id, unresolved);
    local::inspect_script(&mut local::ScriptInvocation {
        state: context.state,
        build: context.build,
        workflow,
        job,
        step,
        working,
        id: &id,
        scenario: context.scenario,
        env: &step_env,
        restrictions,
        unresolved,
    });
    if step.uses.is_some() {
        local::inspect_action(&mut local::ActionInvocation {
            build: context.build,
            actions: scope.actions,
            workflow,
            job,
            step,
            id: &id,
            scenario: context.scenario,
            env: &step_env,
            restrictions,
            unresolved,
        });
    }
    if step.command.is_some() && seen == (restrictions.len(), unresolved.len()) {
        unresolved.push(format!(
            "{id}: run command not recognised as a check; its exit status is not classified"
        ));
    }
    step_summary(step, working)
}

fn command_span(
    bytes: &[u8],
    text: &str,
    cursor: &mut usize,
) -> Option<crate::model::evidence::ByteSpan> {
    let span = crate::model::evidence::raw_byte_span_after(bytes, text.as_bytes(), *cursor)?;
    *cursor = usize::try_from(span.end).ok()?;
    Some(span)
}
