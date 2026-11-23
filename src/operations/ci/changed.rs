//! The file list `ci_protection` is given, as the graph spells it. A path
//! that names no repository file binds to nothing rather than to the root.

use crate::engine::RepositoryState;
use blazingly_json::{Value, json};
use std::collections::BTreeSet;

/// A listed path normalised to `/` separators without a leading `./`, and
/// the reason it names no repository file: empty, absolute, escaping the
/// root, or not a file of the graph.
pub(super) fn resolve_path(raw: &str, known: &BTreeSet<String>) -> (String, Option<&'static str>) {
    let mut path = raw.trim().replace('\\', "/");
    while let Some(rest) = path.strip_prefix("./") {
        path = rest.to_owned();
    }
    let bytes = path.as_bytes();
    let reason = if path.is_empty() {
        Some("EMPTY_PATH")
    } else if path.starts_with('/')
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
    {
        Some("ABSOLUTE_PATH")
    } else if path.split('/').any(|part| part == "..") {
        Some("OUTSIDE_REPOSITORY")
    } else if !known.contains(&path) {
        Some("NOT_IN_GRAPH")
    } else {
        None
    };
    (path, reason)
}

/// Graph file labels plus the captured evidence paths (manifests and
/// workflows the language roster may not parse).
pub(super) fn known_files(state: &RepositoryState) -> BTreeSet<String> {
    let mut known = state
        .graph()
        .nodes()
        .iter()
        .filter(|node| node.kind == weavatrix_graph::NodeKind::File)
        .map(|node| node.label.replace('\\', "/"))
        .collect::<BTreeSet<_>>();
    known.extend(state.evidence().paths().map(str::to_owned));
    known
}

pub(super) fn unmatched_row(file: &str, reason: &'static str) -> Value {
    json!({
        "file": file,
        "in_graph": false,
        "unmatched_reason": reason,
        "component": Value::Null,
        "declared_component": Value::Null,
        "declared_components": [],
        "build_membership": {"resolution": "UNMATCHED", "member_ids": [],
                             "target_ids": [], "module_ids": []}
    })
}

#[cfg(test)]
mod tests {
    use super::resolve_path;
    use std::collections::BTreeSet;

    #[test]
    fn listed_paths_are_normalised_or_named_unmatched() {
        let known = BTreeSet::from(["src/lib.rs".to_owned()]);
        assert_eq!(
            resolve_path(".\\src\\lib.rs", &known),
            ("src/lib.rs".to_owned(), None)
        );
        assert_eq!(resolve_path("C:/x.dll", &known).1, Some("ABSOLUTE_PATH"));
        assert_eq!(
            resolve_path("../x.rs", &known).1,
            Some("OUTSIDE_REPOSITORY")
        );
        assert_eq!(resolve_path(" ", &known).1, Some("EMPTY_PATH"));
        assert_eq!(resolve_path("src/new.rs", &known).1, Some("NOT_IN_GRAPH"));
    }
}
