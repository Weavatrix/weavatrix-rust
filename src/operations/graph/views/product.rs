//! Which graph evidence a production-first view counts as product.
//!
//! The path classifier decides most of it: `tests/`, fixture and test-data
//! directories, benchmark and result data. A Rust file is also test code when
//! its parent declares it with `#[cfg(test)] mod name;`: Cargo compiles it
//! only for tests, whatever the file is called. The graph already records
//! that declaration as a `test_only` module symbol in the parent, so the
//! child file is found from the module tree, not from its name.

use crate::engine::RepositoryState;
use crate::operations::health::is_non_product;
use crate::operations::node_path;
use std::collections::{BTreeMap, BTreeSet};
use weavatrix_graph::{AttributeValue, Node, NodeIndex, NodeKind};

pub(in crate::operations) struct ProductScope {
    cfg_test_files: BTreeSet<String>,
}

impl ProductScope {
    pub(in crate::operations) fn new(state: &RepositoryState) -> Self {
        Self {
            cfg_test_files: cfg_test_module_files(state),
        }
    }

    /// Whether a repository file is test, fixture, data or other non-product.
    pub(in crate::operations) fn excludes_path(&self, path: &str) -> bool {
        is_non_product(path) || self.cfg_test_files.contains(path)
    }

    /// Whether a node's evidence is non-product: compiled only for tests, or
    /// written in a non-product file. Nodes without a file stay product.
    pub(in crate::operations) fn excludes_node(&self, node: &Node) -> bool {
        test_only(node) || node_path(node).is_some_and(|path| self.excludes_path(path))
    }
}

fn test_only(node: &Node) -> bool {
    matches!(
        node.attributes.get("test_only"),
        Some(AttributeValue::Bool(true))
    )
}

/// Node kinds counted over non-product evidence only; `node_kinds` minus
/// these is the product census.
pub(in crate::operations) fn non_product_node_kinds(
    state: &RepositoryState,
) -> BTreeMap<String, u64> {
    let scope = ProductScope::new(state);
    let mut kinds = BTreeMap::<String, u64>::new();
    for node in state.graph().nodes() {
        if scope.excludes_node(node) {
            *kinds.entry(node.kind.as_str().to_owned()).or_default() += 1;
        }
    }
    kinds
}

/// Connectivity components without their non-product nodes, largest first.
pub(super) fn product_components(
    state: &RepositoryState,
    components: &[Vec<NodeIndex>],
) -> Vec<Vec<NodeIndex>> {
    let scope = ProductScope::new(state);
    let mut kept = components
        .iter()
        .map(|nodes| {
            nodes
                .iter()
                .copied()
                .filter(|index| {
                    state
                        .graph()
                        .node_at(*index)
                        .is_some_and(|node| !scope.excludes_node(node))
                })
                .collect::<Vec<_>>()
        })
        .filter(|nodes| !nodes.is_empty())
        .collect::<Vec<_>>();
    kept.sort_by_key(|nodes| std::cmp::Reverse(nodes.len()));
    kept
}

/// Rust files that only a `#[cfg(test)]` module declaration pulls into the
/// crate, and every file those files declare in turn.
fn cfg_test_module_files(state: &RepositoryState) -> BTreeSet<String> {
    let mut files = BTreeSet::new();
    // (declaring file, module name) -> every declaration of it is test-only.
    let mut declared = BTreeMap::<(&str, &str), bool>::new();
    for node in state.graph().nodes() {
        if node.kind == NodeKind::File && rust_file(&node.label) {
            files.insert(node.label.as_str());
        }
        if node.kind != NodeKind::Module {
            continue;
        }
        let Some(span) = node.span.as_ref().filter(|span| rust_file(&span.file)) else {
            continue;
        };
        let only = test_only(node);
        declared
            .entry((span.file.as_str(), node.label.as_str()))
            .and_modify(|all| *all &= only)
            .or_insert(only);
    }
    let mut found = BTreeSet::<String>::new();
    let mut pending = declared
        .iter()
        .filter(|(_, only)| **only)
        .flat_map(|((parent, name), _)| child_files(parent, name, &files))
        .collect::<Vec<_>>();
    while let Some(file) = pending.pop() {
        if !found.insert(file.clone()) {
            continue;
        }
        // Everything a test-only file declares is test-only as well.
        for (parent, name) in declared.keys() {
            if *parent == file {
                pending.extend(child_files(parent, name, &files));
            }
        }
    }
    found
}

fn rust_file(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("rs"))
}

/// The file a `mod name;` in `parent` names, when the graph read it:
/// `dir/name.rs` or `dir/name/mod.rs`, where `dir` is the parent's own
/// directory for `mod.rs`, `lib.rs`, `main.rs` and Cargo target roots, and
/// `parent_stem/` beside a plain module file.
fn child_files(parent: &str, name: &str, files: &BTreeSet<&str>) -> Vec<String> {
    let (directory, file) = parent.rsplit_once('/').unwrap_or(("", parent));
    let stem = file.strip_suffix(".rs").unwrap_or(file);
    let target_root = matches!(stem, "mod" | "lib" | "main")
        || matches!(
            directory.rsplit('/').next().unwrap_or(directory),
            "tests" | "benches" | "examples" | "bin"
        );
    let base = match (target_root, directory.is_empty()) {
        (true, true) => String::new(),
        (true, false) => format!("{directory}/"),
        (false, true) => format!("{stem}/"),
        (false, false) => format!("{directory}/{stem}/"),
    };
    [format!("{base}{name}.rs"), format!("{base}{name}/mod.rs")]
        .into_iter()
        .filter(|candidate| files.contains(candidate.as_str()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::child_files;
    use std::collections::BTreeSet;

    #[test]
    fn a_module_declaration_names_its_file_from_the_module_tree() {
        let files = BTreeSet::from([
            "src/analyzer/framework_tests.rs",
            "src/a/b/c.rs",
            "src/a/c.rs",
            "tests/common/mod.rs",
            "src/x/y/mod.rs",
        ]);
        assert_eq!(
            child_files("src/analyzer/mod.rs", "framework_tests", &files),
            vec!["src/analyzer/framework_tests.rs"]
        );
        // `src/a/b.rs` declares `src/a/b/c.rs`, never its sibling `src/a/c.rs`.
        assert_eq!(child_files("src/a/b.rs", "c", &files), vec!["src/a/b/c.rs"]);
        assert_eq!(
            child_files("tests/suite.rs", "common", &files),
            vec!["tests/common/mod.rs"]
        );
        assert_eq!(child_files("src/x.rs", "y", &files), vec!["src/x/y/mod.rs"]);
        assert!(child_files("src/lib.rs", "missing", &files).is_empty());
    }
}
