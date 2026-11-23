//! `get_architecture_contract` with `action: preview` and a
//! `candidate_contract`.

use super::{contract, report};
use crate::engine::RepositoryState;
use blazingly_json::{Value, json};

/// Rows each verdict list of a candidate preview keeps.
const PREVIEW_ROWS: u64 = 20;

/// The candidate is normalised and validated exactly as the contract on disk
/// would be, and the verdict it would produce is returned. Nothing is written.
/// An invalid candidate is an error, never a silent fallback to the
/// configured contract.
pub(in crate::operations::architecture) fn preview_candidate(
    state: &RepositoryState,
    candidate: &Value,
) -> Result<Value, String> {
    let candidate = contract::parsed(candidate.clone())
        .map_err(|error| format!("candidate_contract: {error}"))?;
    // A draft can match thousands of edges; each list keeps its first rows
    // and states its total, and the verdict reads every row.
    let verification = report(state, &candidate, PREVIEW_ROWS)
        .map_err(|error| format!("candidate_contract: {error}"))?;
    Ok(json!({
        "state": "PREVIEW",
        "source": "candidate_contract",
        "contract": candidate,
        "verification": verification,
        "write": "NONE"
    }))
}
