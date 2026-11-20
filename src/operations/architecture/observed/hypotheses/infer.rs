//! A struct that carries a trait's methods counts as an implementation when
//! the graph never recorded an implements edge. Go and structural typing
//! look like that. The struct still has to be named beside the trait.

use super::rules::{self, Shape};
use super::scan::{Impl, Index};
use super::shape::{self, Mark};
use blazingly_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn structural(index: &mut Index) {
    let traits = index
        .symbols
        .iter()
        .filter(|hit| hit.kind == "trait")
        .map(|hit| (hit.label.clone(), hit.path.clone()))
        .collect::<Vec<_>>();
    for (label, path) in traits {
        if index.impls.iter().any(|item| item.trait_label == label) {
            continue;
        }
        let Some(methods) = index.methods.get(&label).cloned() else {
            continue;
        };
        let Some(struct_path) = best_struct(index, &path, &methods) else {
            continue;
        };
        if !linked(index, &path, &label, &struct_path) {
            continue;
        }
        index.implemented.insert(label.clone());
        index.impls.push(Impl {
            trait_label: label,
            trait_path: path,
            source_path: struct_path,
        });
    }
}

fn best_struct(index: &Index, trait_path: &str, methods: &BTreeSet<String>) -> Option<String> {
    let mut best: Option<(usize, String)> = None;
    for hit in &index.symbols {
        if hit.kind != "struct" || hit.path == trait_path {
            continue;
        }
        let Some(owned) = index.methods.get(&hit.label) else {
            continue;
        };
        let shared = owned
            .iter()
            .filter(|name| methods.iter().any(|need| need.eq_ignore_ascii_case(name)))
            .count();
        let specific = owned.iter().any(|name| {
            methods.iter().any(|need| need.eq_ignore_ascii_case(name)) && !generic(name)
        });
        // Every trait method is present, and those methods are most of the struct.
        if shared != methods.len() || shared < 2 || shared * 2 < owned.len() || !specific {
            continue;
        }
        if best.as_ref().is_none_or(|(found, _)| shared > *found) {
            best = Some((shared, hit.path.clone()));
        }
    }
    best.map(|(_, path)| path)
}

fn linked(index: &Index, trait_path: &str, trait_label: &str, struct_path: &str) -> bool {
    if mentions(index, struct_path, trait_label, trait_path) {
        return true;
    }
    // A use-site that names the struct and imports the trait file. A barrel
    // that only declares modules does not reference the struct.
    index.refs.iter().any(|link| {
        link.to_path == struct_path
            && link.to_kind == "struct"
            && link.from_path != trait_path
            && link.from_path != struct_path
            && mentions(index, &link.from_path, trait_label, trait_path)
    })
}

fn mentions(index: &Index, path: &str, trait_label: &str, trait_path: &str) -> bool {
    let referenced = index
        .refs
        .iter()
        .any(|link| link.from_path == path && link.to_label == trait_label);
    let imported = index
        .imports
        .get(path)
        .is_some_and(|names| names.contains(trait_label) || names.contains(trait_path));
    referenced || imported
}

fn generic(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "new" | "drop" | "clone" | "fmt" | "len" | "get" | "set" | "string" | "error" | "default"
    )
}

pub(super) fn lift_styles(
    rows: &mut [Value],
    index: &Index,
    marks: &BTreeMap<Shape, Mark>,
    complete: bool,
) -> bool {
    let graph = directories(index);
    let depth = chain(&graph);
    let families = port_families(index, marks, &graph);
    if families >= 2 {
        let status = if complete {
            rules::PATTERN_SUPPORTED
        } else {
            rules::PATTERN_CANDIDATE
        };
        raise(rows, "ports_and_adapters", status);
    } else if families == 1 {
        raise(rows, "ports_and_adapters", rules::PATTERN_CANDIDATE);
    }
    let Some(depth) = depth else {
        return true;
    };
    if depth >= 3 {
        raise(rows, "layered", rules::PATTERN_CANDIDATE);
    }
    if families >= 1 && depth >= 3 {
        raise(rows, "onion", rules::PATTERN_CANDIDATE);
    }
    false
}

fn raise(rows: &mut [Value], name: &str, status: &str) {
    let Some(row) = rows.iter_mut().find(|item| item["name"] == name) else {
        return;
    };
    let current = row["status"].as_str().unwrap_or("");
    if current == "SUPPORTED" || current == "CONTRADICTED" {
        return;
    }
    if current == "CANDIDATE" && status != "SUPPORTED" {
        return;
    }
    let Some(object) = row.as_object_mut() else {
        return;
    };
    object.insert("status".to_owned(), json!(status));
    let signal = match name {
        "ports_and_adapters" => "cross_directory_ports",
        "layered" => "inward_directory_chain",
        _ => "inward_core",
    };
    if let Some(signals) = object
        .get_mut("observed_signals")
        .and_then(Value::as_array_mut)
    {
        signals.push(json!({"signal": signal}));
    }
}

fn port_families(
    index: &Index,
    marks: &BTreeMap<Shape, Mark>,
    graph: &BTreeMap<String, BTreeSet<String>>,
) -> usize {
    let Some(mark) = marks.get(&Shape::PortAdapter) else {
        return 0;
    };
    mark.labels
        .iter()
        .filter(|label| inward(index, graph, label))
        .count()
}

fn inward(index: &Index, graph: &BTreeMap<String, BTreeSet<String>>, label: &str) -> bool {
    let mut seen = false;
    for item in index.impls.iter().filter(|item| item.trait_label == label) {
        seen = true;
        let port = shape::dir(&item.trait_path);
        let adapter = shape::dir(&item.source_path);
        if port == adapter {
            return false;
        }
        if graph.get(port).is_some_and(|next| next.contains(adapter)) {
            return false;
        }
    }
    seen
}

fn directories(index: &Index) -> BTreeMap<String, BTreeSet<String>> {
    let mut graph = BTreeMap::new();
    for (path, names) in &index.imports {
        for name in names {
            if name.contains('/') {
                connect(&mut graph, path, name);
            }
        }
    }
    for link in &index.refs {
        connect(&mut graph, &link.from_path, &link.to_path);
    }
    graph
}

fn connect(graph: &mut BTreeMap<String, BTreeSet<String>>, from_path: &str, to_path: &str) {
    let from = shape::dir(from_path);
    let to = shape::dir(to_path);
    if from.is_empty() || to.is_empty() || from == to || nested(from, to) || nested(to, from) {
        return;
    }
    graph.entry(to.to_owned()).or_default();
    graph
        .entry(from.to_owned())
        .or_default()
        .insert(to.to_owned());
}

fn nested(outer: &str, inner: &str) -> bool {
    inner.len() > outer.len()
        && inner.as_bytes().get(outer.len()) == Some(&b'/')
        && inner.starts_with(outer)
}

fn chain(graph: &BTreeMap<String, BTreeSet<String>>) -> Option<usize> {
    if graph.is_empty() {
        return Some(1);
    }
    let mut dist = BTreeMap::new();
    for node in graph.keys() {
        dist.insert(node.clone(), 1usize);
    }
    for _ in 0..graph.len() {
        let mut changed = false;
        for (from, targets) in graph {
            let start = dist.get(from).copied().unwrap_or(1);
            for target in targets {
                if dist.get(target).copied().unwrap_or(1) < start + 1 {
                    dist.insert(target.clone(), start + 1);
                    changed = true;
                }
            }
        }
        if !changed {
            return Some(dist.values().copied().max().unwrap_or(1));
        }
    }
    None
}
