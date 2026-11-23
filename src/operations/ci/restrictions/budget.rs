//! The side channels of `ci_restrictions` and how they shrink: the scope
//! echo, the config inputs an answer cites, `max_results` paging, and
//! `token_budget`. Under a budget, config digests, workflow summaries and
//! the unresolved list go before the restrictions, which are the payload,
//! and every list the trim cut says so afterwards.

use super::super::workflow::Workflow;
use crate::operations::token_budget;
use blazingly_json::{Value, json};
use std::collections::BTreeSet;

/// `scope` is a substring of the workflow path. A scope that selects no
/// workflow says so and lists, at most 20, the paths it could have named.
pub(super) fn scope_echo(result: &mut Value, scope: &str, matched: usize, all: &[Workflow]) {
    result["scope"] = json!(scope);
    result["scope_matched"] = json!(matched);
    if matched == 0 {
        let paths = all.iter().take(20).map(|workflow| workflow.path.as_str());
        result["scope_available"] = json!(paths.collect::<Vec<_>>());
        result["scope_available_total"] = json!(all.len());
    }
}

/// `config_inputs.read` keeps only the files this answer cites, its
/// workflows and the sources of its restrictions, as path, digest and size
/// (`bom`/`crlf` appear only when true). `inventory_total` counts every
/// config input read; `analysis_identity.source_manifest_digest` covers
/// them all.
pub(super) fn cite_config_inputs(result: &mut Value, cited: &BTreeSet<String>) {
    let Some(inputs) = result
        .get_mut("config_inputs")
        .and_then(Value::as_object_mut)
    else {
        return;
    };
    let all = inputs
        .get("read")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let read = all
        .iter()
        .filter(|item| {
            item["path"]
                .as_str()
                .is_some_and(|path| cited.contains(path))
        })
        .map(|item| {
            let mut slim = json!({"path": item["path"], "content_digest": item["content_digest"],
                                  "bytes": item["bytes"]});
            for flag in ["bom", "crlf"] {
                if item[flag].as_bool() == Some(true) {
                    slim[flag] = json!(true);
                }
            }
            slim
        })
        .collect::<Vec<_>>();
    inputs.insert("read_total".to_owned(), json!(read.len()));
    inputs.insert("read".to_owned(), json!(read));
    inputs.insert("read_scope".to_owned(), json!("CITED_BY_ANSWER"));
    inputs.insert("inventory_total".to_owned(), json!(all.len()));
}

/// `max_results` pages the workflow summaries and cited config inputs too;
/// a job's steps become a count.
pub(super) fn page_side_channels(result: &mut Value, max: usize) {
    let workflow_total = result["workflows"].as_array().map_or(0, Vec::len);
    if let Some(workflows) = result["workflows"].as_array() {
        let slim = workflows.iter().take(max).map(slim_workflow);
        result["workflows"] = json!(slim.collect::<Vec<_>>());
    }
    result["workflows_total"] = json!(workflow_total);
    result["workflows_truncated"] = json!(workflow_total > max);
    let read_total = length(result, "/config_inputs/read");
    if let Some(read) = result
        .pointer_mut("/config_inputs/read")
        .and_then(Value::as_array_mut)
    {
        read.truncate(max);
    }
    if let Some(object) = result
        .pointer_mut("/config_inputs")
        .and_then(Value::as_object_mut)
    {
        object.insert("read_total".to_owned(), json!(read_total));
        object.insert("read_truncated".to_owned(), json!(read_total > max));
    }
}

fn slim_workflow(workflow: &Value) -> Value {
    let jobs = workflow["jobs"].as_array().map(|jobs| {
        jobs.iter()
            .map(|job| json!({"id": job["id"], "steps": job["steps"].as_array().map_or(0, Vec::len)}))
            .collect::<Vec<_>>()
    });
    json!({
        "path": workflow["path"],
        "content_digest": workflow["content_digest"],
        "triggers": workflow["triggers"],
        "jobs": jobs
    })
}

/// The trimmed lists in trim order, with the total and flag keys that
/// describe each one.
const LISTS: &[(&str, &str, &str)] = &[
    (
        "/config_inputs/read",
        "/config_inputs/read_total",
        "read_truncated",
    ),
    ("/workflows", "/workflows_total", "workflows_truncated"),
    ("/unresolved", "/unresolved_total", "unresolved_truncated"),
];

pub(super) fn apply(result: &mut Value, args: &Value) -> Result<(), String> {
    let Some(budget) = token_budget::requested(args)? else {
        return Ok(());
    };
    // Totals and flags are written before the trim so their bytes are part
    // of the measured answer; afterwards only a flag can flip to true.
    for (list, total, flag) in LISTS {
        let length = length(result, list);
        if result.pointer(total).is_none() {
            set(result, total, json!(length));
        }
        set(result, &flag_pointer(total, flag), json!(false));
    }
    let pointers = LISTS
        .iter()
        .map(|(list, _, _)| *list)
        .chain(std::iter::once("/restrictions"))
        .collect::<Vec<_>>();
    token_budget::fit(result, Some(budget), &pointers);
    for (list, total, flag) in LISTS {
        let count = result.pointer(total).and_then(Value::as_u64).unwrap_or(0);
        let cut = (length(result, list) as u64) < count;
        set(result, &flag_pointer(total, flag), json!(cut));
    }
    let kept = length(result, "/restrictions") as u64;
    let total = result["restrictions_total"].as_u64().unwrap_or(0);
    result["truncated"] = json!(kept < total);
    Ok(())
}

fn length(result: &Value, pointer: &str) -> usize {
    result
        .pointer(pointer)
        .and_then(Value::as_array)
        .map_or(0, Vec::len)
}

/// The flag sits next to its total: `/config_inputs/read_truncated`,
/// `/workflows_truncated`.
fn flag_pointer(total: &str, flag: &str) -> String {
    let parent = total.rsplit_once('/').map_or("", |(parent, _)| parent);
    format!("{parent}/{flag}")
}

fn set(result: &mut Value, pointer: &str, value: Value) {
    let (parent, key) = pointer.rsplit_once('/').unwrap_or(("", pointer));
    let slot = if parent.is_empty() {
        Some(result)
    } else {
        result.pointer_mut(parent)
    };
    if let Some(object) = slot.and_then(Value::as_object_mut) {
        object.insert(key.to_owned(), value);
    }
}
