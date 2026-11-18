//! Matches one rule-table row against [`super::scan`] and [`super::shape`].

use super::rules::{self, Cue, Shape};
use super::scan::{self, Index};
use super::shape::Mark;
use blazingly_json::{Value, json};
use std::collections::BTreeMap;

pub(super) fn rows(index: &Index, marks: &BTreeMap<Shape, Mark>, complete: bool) -> Vec<Value> {
    let mut rows = Vec::new();
    for group in rules::groups() {
        for rule in group {
            if let Some(row) = pattern(rule, index, marks, complete) {
                rows.push(row);
            }
        }
    }
    rows
}

fn pattern(
    rule: &rules::Pattern,
    index: &Index,
    marks: &BTreeMap<Shape, Mark>,
    complete: bool,
) -> Option<Value> {
    let mut evidence = Vec::new();
    let mut lifted = false;
    for cue in rule.cues {
        if let Some(flag) = push_cue(&mut evidence, index, marks, cue, None) {
            lifted |= flag;
        }
    }
    if evidence.is_empty() {
        return None;
    }
    let (status, basis) = if lifted && complete {
        (rules::PATTERN_SUPPORTED, rules::PATTERN_PROVED)
    } else if lifted {
        (rules::PATTERN_CANDIDATE, rules::PATTERN_PARTIAL)
    } else {
        (rules::PATTERN_CANDIDATE, rules::PATTERN_NAMED)
    };
    let name = rule.name;
    let group = rule.group;
    let version = rules::VERSION;
    let mut value = json!({
        "name": name,
        "group": group,
        "status": status,
        "basis": basis,
        "rule_version": version
    });
    if let Some(object) = value.as_object_mut() {
        object.insert("evidence".to_owned(), json!(evidence));
    }
    Some(value)
}

fn push_cue(
    evidence: &mut Vec<Value>,
    index: &Index,
    marks: &BTreeMap<Shape, Mark>,
    cue: &Cue,
    only: Option<&str>,
) -> Option<bool> {
    match cue {
        Cue::Segment(names) => super::names::push_segment(evidence, index, names),
        Cue::Suffix(names) => super::names::push_suffix(evidence, index, names, only),
        Cue::Prefix(names) => super::names::push_prefix(evidence, index, names, only),
        Cue::Every(groups) => super::names::push_every(evidence, index, groups),
        Cue::Verb { minimum, words } => push_verb(evidence, index, *minimum, words, only),
        Cue::Shape(shape) => push_shape(evidence, marks, *shape, only),
        Cue::All(inner) => push_all(evidence, index, marks, inner),
    }
}

fn push_all(
    evidence: &mut Vec<Value>,
    index: &Index,
    marks: &BTreeMap<Shape, Mark>,
    cues: &[Cue],
) -> Option<bool> {
    let scoped = same_trait(index, marks, cues);
    if scoped.is_none() && cues.iter().all(trait_scoped) {
        return None;
    }
    let mut rows = Vec::new();
    let mut lifted = false;
    for cue in cues {
        let flag = push_cue(&mut rows, index, marks, cue, scoped)?;
        lifted |= flag;
    }
    evidence.extend(rows);
    Some(lifted)
}

fn same_trait<'a>(
    index: &'a Index,
    marks: &BTreeMap<Shape, Mark>,
    cues: &[Cue],
) -> Option<&'a str> {
    if cues.iter().any(|cue| !trait_scoped(cue)) {
        return None;
    }
    index.symbols.iter().find_map(|hit| {
        (hit.kind == "trait"
            && cues
                .iter()
                .all(|cue| trait_ok(index, marks, &hit.label, cue)))
        .then_some(hit.label.as_str())
    })
}

fn trait_scoped(cue: &Cue) -> bool {
    match cue {
        Cue::Segment(_) | Cue::Every(_) => false,
        Cue::All(inner) => inner.iter().all(trait_scoped),
        Cue::Suffix(_) | Cue::Prefix(_) | Cue::Verb { .. } | Cue::Shape(_) => true,
    }
}

fn trait_ok(index: &Index, marks: &BTreeMap<Shape, Mark>, label: &str, cue: &Cue) -> bool {
    match cue {
        Cue::Verb { minimum, words } => verb_count(index, label, words) >= usize::from(*minimum),
        Cue::Shape(shape) => marked(marks, *shape, label),
        Cue::Suffix(names) => names.iter().any(|name| named(index, label, name, true)),
        Cue::Prefix(names) => names.iter().any(|name| named(index, label, name, false)),
        Cue::All(inner) => inner.iter().all(|cue| trait_ok(index, marks, label, cue)),
        Cue::Segment(_) | Cue::Every(_) => false,
    }
}

fn named(index: &Index, trait_label: &str, token: &str, suffix: bool) -> bool {
    let matches = |label: &str| {
        if suffix {
            scan::label_has_suffix(label, token)
        } else {
            scan::label_has_prefix(label, token)
        }
    };
    if matches(trait_label) {
        return true;
    }
    index.symbols.iter().any(|hit| {
        hit.kind == "struct"
            && matches(&hit.label)
            && index
                .impls
                .iter()
                .any(|item| item.trait_label == trait_label && item.source_path == hit.path)
    })
}

fn marked(marks: &BTreeMap<Shape, Mark>, shape: Shape, label: &str) -> bool {
    marks
        .get(&shape)
        .is_some_and(|mark| mark.labels.iter().any(|found| found == label))
}

fn push_verb(
    evidence: &mut Vec<Value>,
    index: &Index,
    minimum: u8,
    words: &[&str],
    only: Option<&str>,
) -> Option<bool> {
    for (label, methods) in &index.methods {
        if only.is_some_and(|only| only != label) {
            continue;
        }
        let trait_label = index
            .symbols
            .iter()
            .any(|hit| hit.kind == "trait" && hit.label == *label);
        if !trait_label || verb_count(index, label, words) < usize::from(minimum) {
            continue;
        }
        let matched = words
            .iter()
            .copied()
            .filter(|word| methods.iter().any(|name| name.eq_ignore_ascii_case(word)))
            .take(rules::EVIDENCE_CAP)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let path = index
            .symbols
            .iter()
            .find(|hit| hit.label == *label)
            .map(|hit| hit.path.clone());
        let paths = path.into_iter().collect::<Vec<_>>();
        evidence.push(cue_row("verb", &matched.join(","), &paths, Some(&matched)));
        return Some(false);
    }
    None
}

pub(super) fn verb_count(index: &Index, label: &str, words: &[&str]) -> usize {
    let Some(methods) = index.methods.get(label) else {
        return 0;
    };
    words
        .iter()
        .filter(|word| methods.iter().any(|name| name.eq_ignore_ascii_case(word)))
        .count()
}

fn push_shape(
    evidence: &mut Vec<Value>,
    marks: &BTreeMap<Shape, Mark>,
    shape: Shape,
    only: Option<&str>,
) -> Option<bool> {
    let mark = marks.get(&shape)?;
    if only.is_some_and(|label| !mark.labels.iter().any(|found| found == label)) {
        return None;
    }
    if mark.labels.is_empty() && mark.paths.is_empty() {
        return None;
    }
    evidence.push(cue_row(
        "shape",
        rules::shape_name(shape),
        &mark.paths,
        Some(&mark.labels),
    ));
    Some(rules::strong(shape))
}

pub(super) fn cue_row(
    cue: &str,
    matched: &str,
    paths: &[String],
    symbols: Option<&[String]>,
) -> Value {
    let mut value = json!({"cue": cue, "match": matched});
    let Some(object) = value.as_object_mut() else {
        return value;
    };
    object.insert("paths".to_owned(), json!(paths));
    if let Some(symbols) = symbols {
        object.insert("symbols".to_owned(), json!(symbols));
    }
    value
}
