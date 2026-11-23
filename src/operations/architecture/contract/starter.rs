//! The derived starter contract offered when no contract is configured.

use crate::engine::RepositoryState;
use blazingly_json::{Value, json};
use std::collections::BTreeSet;

/// Languages of data, schema, configuration and documentation files:
/// inventory, not production modules.
const NOT_CODE: &[&str] = &[
    "json",
    "kubernetes",
    "yaml",
    "toml",
    "markdown",
    "mdx",
    "rst",
    "asciidoc",
    "mermaid",
    "css",
    "html",
    "xml",
    "text",
    "sql",
    "graphql",
    "protobuf",
    "terraform",
    "app_store",
];

pub(in crate::operations::architecture) fn starter(state: &RepositoryState) -> Value {
    // Components describe production modules. Documentation, CI descriptors
    // and tool configuration are inventory, not architecture, and a root-level
    // entry script is one `root` component rather than a component per file.
    let mut roots = BTreeSet::new();
    let mut root_files = BTreeSet::new();
    for node in state
        .graph()
        .nodes()
        .iter()
        .filter(|node| node.kind == weavatrix_graph::NodeKind::File)
        .filter(|node| !crate::operations::health::is_non_product(&node.label))
    {
        match node.label.split_once('/') {
            Some((first, _)) => {
                roots.insert(first.to_owned());
            }
            None if node.language.as_deref().is_some_and(is_code) => {
                root_files.insert(node.label.clone());
            }
            None => {}
        }
    }
    let mut components = roots
        .into_iter()
        .map(|root| json!({"id": root.replace('_', "-"), "name": root, "paths": [root]}))
        .collect::<Vec<_>>();
    if !root_files.is_empty() {
        components.push(json!({
            "id": "root",
            "name": "root",
            "paths": root_files.into_iter().collect::<Vec<_>>()
        }));
    }
    json!({
        "architectureContractV": 1,
        "name": "Derived no-regressions architecture",
        "style": "modular-components",
        "enforcement": "ratchet",
        "components": components,
        "dependencyRules": [],
        "budgets": {
            "runtimeCycles": 0,
            "maxFileLoc": 300,
            "maxFunctionLoc": 100
        },
        "exceptions": [],
        "ratchet": {"baseline": {"fingerprints": [], "metrics": {}}}
    })
}

/// Whether a graph language label names program code. A root-level file
/// joins the starter's `root` component, and a long file is an `oversized`
/// smell, only when it is code.
pub(in crate::operations::architecture) fn is_code(language: &str) -> bool {
    !language.is_empty() && !NOT_CODE.contains(&language)
}
