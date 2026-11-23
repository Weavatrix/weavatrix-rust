//! `token_budget` for `ci_restrictions`. Config digests, workflow
//! summaries and the unresolved list go before the restrictions, which are
//! the payload, and every list the trim cut says so afterwards.

use crate::operations::token_budget;
use blazingly_json::{Value, json};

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
