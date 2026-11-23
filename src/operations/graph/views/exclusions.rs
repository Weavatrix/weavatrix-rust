use crate::engine::RepositoryState;
use blazingly_json::{Value, json};

/// The bounded list of directories the scan left out although they hold
/// files the analyzer reads everywhere else: the ones the directory policy
/// pruned, and the ones only Git's machine-local exclusions removed
/// (`git_info_exclude`, `git_global_excludes`).
///
/// The policy itself is fixed and stated in the tool description, so it is
/// not repeated in every answer. A directory the repository's own ignore
/// files exclude is not listed: that is the repository's visible choice.
/// `.git/info/exclude` and the global excludes file are not in the
/// repository, so what they remove is named here.
pub(in crate::operations) fn scan_exclusions(state: &RepositoryState) -> Value {
    let found = state.scan_exclusions();
    let directories = found
        .directories
        .iter()
        .map(|directory| {
            let mut row = json!({
                "path": directory.path,
                "reason": directory.reason,
                "candidate_files": directory.candidate_files
            });
            if directory.truncated
                && let Some(object) = row.as_object_mut()
            {
                object.insert("candidate_files_capped".to_owned(), json!(true));
            }
            row
        })
        .collect::<Vec<_>>();
    json!({
        "directories": directories,
        "truncated": found.truncated
    })
}

/// The same evidence, only when the policy pruned a directory worth naming.
pub(in crate::operations) fn listed_scan_exclusions(state: &RepositoryState) -> Option<Value> {
    let found = state.scan_exclusions();
    (!found.directories.is_empty() || found.truncated).then(|| scan_exclusions(state))
}
