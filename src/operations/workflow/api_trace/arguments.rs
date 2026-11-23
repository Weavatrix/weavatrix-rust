//! The argument contract of `trace_api_contract`: every advertised key is
//! read, and a key or a type the tool does not read is an error rather than a
//! silently ignored option.

use crate::operations::{optional_bool, optional_str, optional_u64, reject_unknown_arguments};
use blazingly_json::Value;

/// Keys besides the shared ones; this list mirrors the catalog schema.
const KEYS: &[&str] = &[
    "backend",
    "clients",
    "transport",
    "method",
    "path",
    "changed_files",
    "include_tests",
    "include_classified",
    "max_endpoints",
    "max_matches",
    "max_source_files",
    "max_source_file_bytes",
    "runtime_evidence_files",
    "runtime_evidence_max_age_hours",
    "response_detail",
    "page_size",
    "per_item_limit",
    "cursor",
];

const INTEGERS: &[&str] = &[
    "max_endpoints",
    "max_matches",
    "max_source_files",
    "max_source_file_bytes",
    "runtime_evidence_max_age_hours",
    "page_size",
    "per_item_limit",
];

pub(super) fn validate(args: &Value) -> Result<(), String> {
    if args.get("runtime_config").is_some() {
        return Err(
            "runtime_config is not revision-bound evidence; use runtime_evidence_files".to_owned(),
        );
    }
    reject_unknown_arguments("trace_api_contract", args, KEYS)?;
    for key in INTEGERS {
        optional_u64(args, key)?;
    }
    for key in ["include_tests", "include_classified"] {
        optional_bool(args, key)?;
    }
    for key in ["transport", "method", "path", "response_detail", "cursor"] {
        optional_str(args, key)?;
    }
    if args
        .get("runtime_evidence_files")
        .is_some_and(|files| files.as_object().is_none())
    {
        return Err(
            "runtime_evidence_files must be an object of repository name to report path".to_owned(),
        );
    }
    Ok(())
}
