//! Structural cues. A plain impl does not count as a mention of the trait:
//! the Implements edge leaves the file, and the trait path is not a type use.

use super::rules::{self, Shape};
use super::scan::Index;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct Mark {
    pub labels: Vec<String>,
    pub paths: Vec<String>,
}

pub(super) fn evaluate(index: &Index) -> BTreeMap<Shape, Mark> {
    let mut marks = BTreeMap::new();
    families(index, &mut marks);
    built(index, &mut marks);
    super::layout::files(index, &mut marks);
    super::layout::links(index, &mut marks);
    if marks.contains_key(&Shape::WrapChain) && !index.endpoints.is_empty() {
        keep(&mut marks, Shape::HttpChain, "endpoints", "");
    }
    marks
}

fn families(index: &Index, marks: &mut BTreeMap<Shape, Mark>) {
    let mut grouped: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (slot, item) in index.impls.iter().enumerate() {
        grouped
            .entry(item.trait_label.as_str())
            .or_default()
            .push(slot);
    }
    for (label, slots) in grouped {
        classify(index, marks, label, &slots);
        null_object(index, marks, &slots);
    }
    for hit in &index.symbols {
        if hit.kind == "trait"
            && index
                .methods
                .get(&hit.label)
                .is_some_and(|methods| methods.len() >= 3)
        {
            keep(marks, Shape::ManyMethods, &hit.label, &hit.path);
        }
    }
}

fn classify(index: &Index, marks: &mut BTreeMap<Shape, Mark>, label: &str, slots: &[usize]) {
    let mut files = Vec::new();
    let mut cross = false;
    for slot in slots {
        let item = &index.impls[*slot];
        if dir(&item.source_path) != dir(&item.trait_path) {
            cross = true;
        }
        if !files.contains(&item.source_path.as_str()) {
            files.push(item.source_path.as_str());
        }
    }
    if cross {
        keep(
            marks,
            Shape::PortAdapter,
            label,
            files.first().copied().unwrap_or(""),
        );
    }
    let mut wrap = Vec::new();
    let mut plain = Vec::new();
    let mut foreign_path = None;
    for path in &files {
        let sibling = sibling(index, path, label);
        let extra = extra(index, path, label);
        if sibling || extra {
            wrap.push((*path, sibling, extra));
        } else {
            plain.push(*path);
            if foreign(index, path, label) {
                foreign_path = Some(*path);
            }
        }
    }
    if files.len() >= 2 && wrap.is_empty() {
        keep(marks, Shape::Polymorphic, label, files[0]);
    }
    if wrap.iter().any(|(_, is_sibling, _)| *is_sibling) && plain.len() >= 2 {
        keep(marks, Shape::Composite, label, wrap[0].0);
    } else if wrap.len() >= 2 {
        keep(marks, Shape::WrapChain, label, wrap[0].0);
    } else if wrap.iter().any(|(_, is_sibling, _)| *is_sibling) {
        keep(marks, Shape::ProxyWrap, label, wrap[0].0);
    } else if wrap.iter().any(|(_, _, is_extra)| *is_extra) {
        keep(marks, Shape::Wraps, label, wrap[0].0);
    }
    if let Some(path) = foreign_path {
        keep(marks, Shape::ForeignAdapt, label, path);
    }
}

fn null_object(index: &Index, marks: &mut BTreeMap<Shape, Mark>, slots: &[usize]) {
    for hit in &index.symbols {
        if hit.kind != "struct" {
            continue;
        }
        let named = ["Null", "Noop", "Empty"]
            .iter()
            .any(|prefix| super::scan::label_has_prefix(&hit.label, prefix));
        let inside = slots
            .iter()
            .any(|slot| index.impls[*slot].source_path == hit.path);
        if named && inside {
            keep(marks, Shape::NullObject, &hit.label, &hit.path);
        }
    }
}

fn built(index: &Index, marks: &mut BTreeMap<Shape, Mark>) {
    for link in &index.refs {
        if link.from_kind != "function" && link.from_kind != "method" {
            continue;
        }
        if link.to_kind != "struct" || link.from_path == link.to_path {
            continue;
        }
        for item in &index.impls {
            if item.source_path != link.to_path || !knows(index, &link.from_path, item) {
                continue;
            }
            keep(marks, Shape::Constructs, &item.trait_label, &link.from_path);
            let files = index
                .impls
                .iter()
                .filter(|other| other.trait_label == item.trait_label)
                .map(|other| other.source_path.as_str())
                .collect::<BTreeSet<_>>();
            if files.len() >= 2 {
                keep(
                    marks,
                    Shape::AbstractFamily,
                    &item.trait_label,
                    &link.from_path,
                );
            }
        }
    }
}

fn sibling(index: &Index, source: &str, trait_label: &str) -> bool {
    index.refs.iter().any(|link| {
        link.from_path == source
            && link.to_kind == "struct"
            && link.to_path != source
            && index
                .impls
                .iter()
                .any(|item| item.trait_label == trait_label && item.source_path == link.to_path)
    })
}

fn extra(index: &Index, source: &str, trait_label: &str) -> bool {
    index.refs.iter().any(|link| {
        link.from_path == source && link.to_kind == "trait" && link.to_label == trait_label
    })
}

fn foreign(index: &Index, source: &str, trait_label: &str) -> bool {
    index.refs.iter().any(|link| {
        link.from_path == source
            && link.to_kind == "struct"
            && link.to_path != source
            && !index
                .impls
                .iter()
                .any(|item| item.trait_label == trait_label && item.source_path == link.to_path)
    })
}

fn knows(index: &Index, path: &str, item: &super::scan::Impl) -> bool {
    // Import edges land on the file, not on the trait symbol.
    let imported = index
        .imports
        .get(path)
        .is_some_and(|names| names.contains(&item.trait_label) || names.contains(&item.trait_path));
    imported
        || index
            .refs
            .iter()
            .any(|link| link.from_path == path && link.to_label == item.trait_label)
}

pub(super) fn keep(marks: &mut BTreeMap<Shape, Mark>, shape: Shape, label: &str, path: &str) {
    let mark = marks.entry(shape).or_default();
    if !label.is_empty()
        && mark.labels.len() < rules::EVIDENCE_CAP
        && !mark.labels.iter().any(|found| found == label)
    {
        mark.labels.push(label.to_owned());
    }
    if !path.is_empty()
        && mark.paths.len() < rules::EVIDENCE_CAP
        && !mark.paths.iter().any(|found| found == path)
    {
        mark.paths.push(path.to_owned());
    }
}

pub(super) fn dir(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(head, _)| head)
}
