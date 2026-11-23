//! Code no pattern covers, and style smells that are not pattern gaps.

use super::super::scan::Index;
use crate::operations::architecture::contract::is_code;
use blazingly_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const CODE: &[&str] = &[
    "function",
    "method",
    "struct",
    "enum",
    "trait",
    "type_alias",
    "constant",
    "static",
];

pub(in crate::operations::architecture::observed::hypotheses) fn uncovered(
    index: &Index,
    patterns: &[Value],
) -> (usize, Vec<String>) {
    let covered = covered(index, patterns);
    let mut files = index
        .symbols
        .iter()
        .filter(|hit| CODE.contains(&hit.kind.as_str()))
        .map(|hit| hit.path.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|path| !covered.contains(path))
        .collect::<Vec<_>>();
    let count = files.len();
    files.truncate(4);
    (count, files)
}

fn covered(index: &Index, patterns: &[Value]) -> BTreeSet<String> {
    let mut paths = BTreeSet::new();
    for item in &index.impls {
        paths.insert(item.source_path.clone());
        paths.insert(item.trait_path.clone());
    }
    for pattern in patterns {
        let Some(rows) = pattern.get("evidence").and_then(Value::as_array) else {
            continue;
        };
        for row in rows {
            let Some(items) = row.get("paths").and_then(Value::as_array) else {
                continue;
            };
            for path in items.iter().filter_map(Value::as_str) {
                paths.insert(path.to_owned());
            }
        }
    }
    paths
}

pub(in crate::operations::architecture::observed::hypotheses) fn smells(
    index: &Index,
) -> Vec<Value> {
    let mut rows = Vec::new();
    push(
        &mut rows,
        "late_import",
        "a script import sits below other code",
        &late_imports(index),
    );
    push(
        &mut rows,
        "named_export",
        "a function name contains export",
        &named_exports(index),
    );
    push(
        &mut rows,
        "oversized",
        "a file is longer than 300 lines",
        &oversized(index),
    );
    if follows_oop(index) {
        push(
            &mut rows,
            "god_type",
            "a type has at least 12 methods",
            &god_types(index),
        );
        push(
            &mut rows,
            "logic_outside",
            "free functions in the type file reference that type",
            &outside(index),
        );
        push(
            &mut rows,
            "many_types",
            "one file holds at least four types",
            &many_types(index),
        );
    }
    rows.truncate(6);
    rows
}

fn push(rows: &mut Vec<Value>, name: &str, basis: &str, paths: &[String]) {
    if paths.is_empty() || rows.len() == 6 {
        return;
    }
    let mut value = json!({"name": name, "status": "CANDIDATE", "basis": basis});
    if let Some(object) = value.as_object_mut() {
        object.insert("paths".to_owned(), json!(paths));
    }
    rows.push(value);
}

fn late_imports(index: &Index) -> Vec<String> {
    let mut paths = Vec::new();
    for (path, line) in &index.import_lines {
        if *line < 5 || paths.iter().any(|found| found == path) || paths.len() == 4 {
            continue;
        }
        let Some(file) = index.files.get(path) else {
            continue;
        };
        if !matches!(file.language.as_str(), "javascript" | "typescript" | "mdx") {
            continue;
        }
        if u64::from(*line) * 2 <= file.lines {
            continue;
        }
        let earlier = index
            .symbols
            .iter()
            .any(|hit| hit.path == *path && hit.line > 0 && hit.line < *line);
        if earlier {
            paths.push(path.clone());
        }
    }
    paths
}

/// A script module that names a function after exporting re-implements the
/// module system. Only JavaScript and TypeScript have that smell: a Rust
/// `fn export` is an ordinary verb.
fn named_exports(index: &Index) -> Vec<String> {
    let mut paths = Vec::new();
    for hit in &index.symbols {
        if !matches!(hit.kind.as_str(), "function" | "method") || !says_export(&hit.label) {
            continue;
        }
        let script = index
            .files
            .get(&hit.path)
            .is_some_and(|file| matches!(file.language.as_str(), "javascript" | "typescript"));
        if !script {
            continue;
        }
        if paths.iter().any(|found| found == &hit.path) || paths.len() == 4 {
            continue;
        }
        paths.push(hit.path.clone());
    }
    paths
}

fn says_export(label: &str) -> bool {
    let token = label.rsplit([':', '/', '\\']).next().unwrap_or(label);
    pieces(token)
        .iter()
        .any(|word| word == "export" || word == "exports")
}

fn pieces(token: &str) -> Vec<String> {
    let mut words = Vec::new();
    for chunk in token.split(['_', '-', '.']) {
        let mut start = 0;
        let bytes = chunk.as_bytes();
        for index in 1..bytes.len() {
            if bytes[index].is_ascii_uppercase() && bytes[index - 1].is_ascii_lowercase() {
                words.push(chunk[start..index].to_ascii_lowercase());
                start = index;
            }
        }
        if start < chunk.len() {
            words.push(chunk[start..].to_ascii_lowercase());
        }
    }
    words
}

/// Long source files. Data, configuration and documentation files are not
/// code, however long they are.
fn oversized(index: &Index) -> Vec<String> {
    index
        .files
        .iter()
        .filter(|(_, file)| file.lines > 300 && is_code(&file.language))
        .map(|(path, _)| path.clone())
        .take(4)
        .collect()
}

fn follows_oop(index: &Index) -> bool {
    index.methods.keys().any(|label| {
        index
            .symbols
            .iter()
            .any(|hit| hit.label == *label && matches!(hit.kind.as_str(), "struct" | "trait"))
    })
}

fn god_types(index: &Index) -> Vec<String> {
    let mut paths = Vec::new();
    for (label, methods) in &index.methods {
        if methods.len() < 12 {
            continue;
        }
        let Some(hit) = index
            .symbols
            .iter()
            .find(|hit| hit.label == *label && matches!(hit.kind.as_str(), "struct" | "trait"))
        else {
            continue;
        };
        if paths.len() < 4 && !paths.contains(&hit.path) {
            paths.push(hit.path.clone());
        }
    }
    paths
}

fn outside(index: &Index) -> Vec<String> {
    let mut counts = BTreeMap::<(String, String), BTreeSet<String>>::new();
    for link in &index.refs {
        if link.from_kind != "function"
            || link.to_kind != "struct"
            || link.from_path != link.to_path
        {
            continue;
        }
        counts
            .entry((link.from_path.clone(), link.to_label.clone()))
            .or_default()
            .insert(link.from_label.clone());
    }
    let mut paths = Vec::new();
    for ((path, _), functions) in counts {
        if functions.len() >= 3 && paths.len() < 4 && !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths
}

fn many_types(index: &Index) -> Vec<String> {
    let mut counts = BTreeMap::<&str, usize>::new();
    for hit in &index.symbols {
        if hit.kind == "struct" {
            *counts.entry(hit.path.as_str()).or_default() += 1;
        }
    }
    counts
        .into_iter()
        .filter(|(_, count)| *count >= 4)
        .map(|(path, _)| path.to_owned())
        .take(4)
        .collect()
}
