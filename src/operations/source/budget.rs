//! How a `search_code` answer accounts for the bounds that cut it.

use blazingly_json::{Value, json};

/// Records the cuts on a rendered search answer after the token-budget trim.
///
/// `cut` is whether `max_results` (or the backend cap) cut the matches, and
/// how many matches were returned before the budget. A budget below one match
/// would answer "no matches" for a query that has them, so the first match is
/// kept and the budget receipt reports the overrun. Each bound that cut the
/// answer is named in `limits`.
pub(super) fn account(
    rendered: &mut Value,
    budgeted: bool,
    first: Option<Value>,
    cut: (bool, usize),
) {
    let (truncated, returned_matches) = cut;
    let mut limits = Vec::new();
    if truncated {
        limits.push("max_results");
    }
    if budgeted {
        let mut kept = rendered["matches"].as_array().map_or(0, Vec::len);
        if kept == 0
            && let (Some(first), Some(matches)) = (
                first,
                rendered
                    .pointer_mut("/matches")
                    .and_then(Value::as_array_mut),
            )
        {
            matches.push(first);
            kept = 1;
            if let Some(dropped) = rendered.pointer_mut("/token_budget/dropped_items") {
                *dropped = json!(dropped.as_u64().unwrap_or(1).saturating_sub(1));
            }
        }
        if kept < returned_matches {
            limits.push("token_budget");
            if let Some(value) = rendered.pointer_mut("/totals/returned_matches") {
                *value = json!(kept);
            }
            if let Some(value) = rendered.pointer_mut("/truncated") {
                *value = json!(true);
            }
        }
    }
    if !limits.is_empty()
        && let Some(object) = rendered.as_object_mut()
    {
        object.insert("limits".to_owned(), json!(limits));
    }
}
