//! Evidence-led verified-change orchestration.

mod checks;
mod context;
mod model;
mod summary;
mod test_plan;
mod verdict;

use crate::engine::RepositoryState;
use crate::operations::{arg_str, optional_str};
use blazingly_json::{Value, json};
use checks::build_checks;
use context::build_context;
use test_plan::build_test_evidence;
use verdict::assess;

fn impact_arguments(args: &Value) -> Value {
    let mut impact_args = args.clone();
    if let Some(object) = impact_args.as_object_mut() {
        if !object.contains_key("depth")
            && let Some(value) = object.get("impact_depth").cloned()
        {
            object.insert("depth".to_owned(), value);
        }
        if !object.contains_key("max_nodes")
            && let Some(value) = object.get("max_impact_nodes").cloned()
        {
            object.insert("max_nodes".to_owned(), value);
        }
    }
    impact_args
}

pub(in crate::operations) fn verified_change(
    state: &RepositoryState,
    args: &Value,
) -> Result<Value, String> {
    let expanded = crate::operations::history::expand_range_args(args)?;
    let args = expanded.as_ref().unwrap_or(args);
    let task = arg_str(args, "task")?;
    let phase = optional_str(args, "phase")?.unwrap_or("plan");
    if !matches!(phase, "plan" | "verify") {
        return Err("phase must be plan or verify".to_owned());
    }
    let full_sections = summary::requested(args)?;
    let base_ref = optional_str(args, "base_ref")?
        .or(optional_str(args, "base")?)
        .unwrap_or("HEAD");
    let (impact, plan) = super::change::analyze(
        state,
        &impact_arguments(args),
        Some(super::change::PlanBounds::default()),
    )?;
    let files = impact["changed_files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let context = build_context(state, phase, task, &files, &impact, args)?;
    let checks = build_checks(state, phase, base_ref, task, &files, args)?;
    let tests = build_test_evidence(plan, args)?;
    let assessment = assess(phase, &files, &checks, &tests);

    // The verdict above read the complete checks; only the answer is bounded.
    let mut report = json!({
        "schemaVersion": "weavatrix.verified-change.v1",
        "status": "COMPLETE",
        "task": task,
        "phase": phase,
        "verdict": assessment.verdict,
        "blockers": assessment.blockers,
        "blocker_evidence": assessment.blocker_evidence,
        "changeImpact": impact,
        "retrieval": context.retrieval,
        "editContexts": context.edit_contexts,
        "editContextsTotal": context.edit_contexts_total,
        "editContextsTruncated": context.edit_contexts_total > context.edit_contexts.len(),
        "dataFlow": context.data_flow,
        "graphBaseline": checks.graph_baseline,
        "architecture": checks.architecture,
        "audit": checks.audit,
        "duplicates": checks.duplicates,
        "apiContract": checks.api_contract,
        "tests": tests.value,
        "limitations": assessment.limitations,
        "source_mutation": "NONE",
        "test_execution": tests.value["execution"].clone()
    });
    summary::apply(&mut report, &full_sections)?;
    Ok(report)
}
