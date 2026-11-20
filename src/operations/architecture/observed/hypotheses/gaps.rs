//! Pain beside a pattern hit. An unfinished shape is not a proved pattern.
//! A proved pattern can replace a weaker name on the same code.

use super::rules::{self, Shape};
use super::scan::Index;
use super::shape::Mark;
use blazingly_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const GAP_CAP: usize = 6;
const SUBSTITUTES: &[(&str, &str, &str)] = &[
    (
        "repository",
        "active_record",
        "a separated port already covers the record verbs",
    ),
    (
        "strategy",
        "command",
        "several implementations share one port",
    ),
    (
        "decorator",
        "proxy",
        "the wrapper is the same port with extra behavior",
    ),
    ("object_pool", "flyweight", "the shared objects are pooled"),
];

pub(super) fn rows(
    index: &Index,
    marks: &BTreeMap<Shape, Mark>,
    patterns: &[Value],
    cyclic: bool,
) -> Vec<Value> {
    let mut rows = Vec::new();
    unfinished_port(index, marks, &mut rows);
    if cyclic {
        push(
            &mut rows,
            "unfinished",
            "layered",
            "dependency_direction",
            "directories depend on each other in a cycle",
            None,
            &[],
        );
    }
    unfinished_front(index, &mut rows);
    unfinished_hub(index, &mut rows);
    substitutes(patterns, &mut rows);
    rows.truncate(GAP_CAP);
    rows
}

fn unfinished_port(index: &Index, marks: &BTreeMap<Shape, Mark>, rows: &mut Vec<Value>) {
    let mut seen = BTreeSet::new();
    for item in &index.impls {
        if !seen.insert(item.trait_label.clone()) {
            continue;
        }
        if super::cues::verb_count(index, &item.trait_label, rules::REPOSITORY_VERBS) < 2 {
            continue;
        }
        if marked(marks, Shape::PortAdapter, &item.trait_label) {
            continue;
        }
        let same_dir = index
            .impls
            .iter()
            .filter(|other| other.trait_label == item.trait_label)
            .all(|other| {
                super::shape::dir(&other.source_path) == super::shape::dir(&other.trait_path)
            });
        if !same_dir {
            continue;
        }
        let evidence = vec![super::cues::cue_row(
            "impl",
            &item.trait_label,
            std::slice::from_ref(&item.source_path),
            None,
        )];
        push(
            rows,
            "unfinished",
            "repository",
            "enterprise",
            "an implementation exists, and it sits in the same directory as the port",
            None,
            &evidence,
        );
        return;
    }
}

fn unfinished_front(index: &Index, rows: &mut Vec<Value>) {
    let Some((super::layout::Reach::Fat, label, path)) = super::layout::front_reach(index) else {
        return;
    };
    let evidence = vec![super::cues::cue_row(
        "shape",
        "facade",
        &[path],
        Some(&[label]),
    )];
    push(
        rows,
        "unfinished",
        "facade",
        "gof-structural",
        "one function reaches types in several directories, and its file holds more than the front door",
        None,
        &evidence,
    );
}

fn unfinished_hub(index: &Index, rows: &mut Vec<Value>) {
    let Some((super::layout::HubSplit::Coupled, label, path)) = super::layout::hub_split(index)
    else {
        return;
    };
    let evidence = vec![super::cues::cue_row(
        "shape",
        "hub",
        &[path],
        Some(&[label]),
    )];
    push(
        rows,
        "unfinished",
        "mediator",
        "gof-behavioral",
        "one type names many others, and those others still name each other",
        None,
        &evidence,
    );
}

fn substitutes(patterns: &[Value], rows: &mut Vec<Value>) {
    for (better, weaker, basis) in SUBSTITUTES {
        let proved = patterns
            .iter()
            .any(|item| item["name"] == *better && item["status"] == rules::PATTERN_SUPPORTED);
        let named = patterns
            .iter()
            .any(|item| item["name"] == *weaker && item["status"] == rules::PATTERN_CANDIDATE);
        if !proved || !named {
            continue;
        }
        push(
            rows,
            "substitute",
            better,
            group_of(better),
            basis,
            Some(weaker),
            &[],
        );
    }
}

fn marked(marks: &BTreeMap<Shape, Mark>, shape: Shape, label: &str) -> bool {
    marks
        .get(&shape)
        .is_some_and(|mark| mark.labels.iter().any(|found| found == label))
}

fn group_of(name: &str) -> &'static str {
    rules::groups()
        .into_iter()
        .flatten()
        .find(|rule| rule.name == name)
        .map_or("enterprise", |rule| rule.group)
}

fn push(
    rows: &mut Vec<Value>,
    kind: &str,
    pattern: &str,
    group: &str,
    basis: &str,
    instead_of: Option<&str>,
    evidence: &[Value],
) {
    if rows.len() >= GAP_CAP {
        return;
    }
    let status = rules::PATTERN_CANDIDATE;
    let mut value = json!({
        "kind": kind,
        "pattern": pattern,
        "group": group,
        "status": status,
        "basis": basis
    });
    let Some(object) = value.as_object_mut() else {
        return;
    };
    if let Some(instead_of) = instead_of {
        object.insert("instead_of".to_owned(), json!(instead_of));
    }
    object.insert("evidence".to_owned(), json!(evidence));
    rows.push(value);
}
