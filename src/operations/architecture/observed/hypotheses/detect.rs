//! Evaluates [`super::rules`]. It records hits. It does not choose names.

use super::rules::{self};
use super::{cues, infer, scan, shape};
use crate::engine::RepositoryState;
use blazingly_json::{Value, json};
use std::collections::BTreeSet;

const STYLE_PATTERNS: &[&str] = &[
    "mvc",
    "mvp",
    "mvvm",
    "cqrs",
    "event_sourcing",
    "event_bus",
    "pub_sub",
    "plugin",
];
const STYLE_PATTERN_BASIS: &str =
    "a style-level pattern cue matched; folder roles did not rank higher";
const IDIOM_BASIS: &str = "a language layout matched; folder roles did not rank higher";
const DEPLOYMENT_BASIS: &str = "two or more packages and no ranked style";

pub(super) fn report(state: &RepositoryState, hypotheses: &mut [Value], complete: bool) -> Value {
    let mut value = json!({
        "rule_table": rules::TABLE,
        "rule_version": rules::VERSION,
        "note": rules::NOTE
    });
    let Some(object) = value.as_object_mut() else {
        return value;
    };
    object.insert("style_rank".to_owned(), json!(rules::STYLE_RANK));
    object.insert("pattern_catalog".to_owned(), catalog());
    object.insert("closure".to_owned(), closure());
    let index = scan::build(state);
    let marks = shape::evaluate(&index);
    let cyclic = infer::lift_styles(hypotheses, &index, &marks, complete);
    let found = cues::rows(&index, &marks, complete);
    let pain = super::gaps::rows(&index, &marks, &found, cyclic);
    let idiom = rules::languages::matched(&index.languages, &index.segments, &index.directories);
    let (uncontrolled, sample) = super::names::surface::uncovered(&index, &found);
    let smells = super::names::surface::smells(&index);
    let architecture = architecture(hypotheses, &found, idiom, &index.directories);
    let verdict = health(&architecture, &found, &pain, &smells, uncontrolled, &sample);
    let languages = index.languages.iter().cloned().collect::<Vec<_>>();
    object.insert("languages".to_owned(), json!(languages));
    object.insert("architecture".to_owned(), architecture);
    object.insert("patterns".to_owned(), json!(found));
    object.insert("gaps".to_owned(), json!(pain));
    object.insert("health".to_owned(), verdict);
    value
}

fn catalog() -> Value {
    let mut names = Vec::new();
    for group in rules::groups() {
        for rule in group {
            names.push(rule.name);
        }
    }
    json!(names)
}

fn architecture(
    hypotheses: &[Value],
    patterns: &[Value],
    idiom: Option<&str>,
    directories: &BTreeSet<String>,
) -> Value {
    let winner = pick(hypotheses);
    let pattern_style = if winner.is_some() {
        None
    } else if let Some(name) = idiom {
        Some((name, rules::PATTERN_CANDIDATE))
    } else {
        style_pattern(patterns, directories)
    };
    let mut value = json!({});
    let Some(object) = value.as_object_mut() else {
        return value;
    };
    if let Some((name, status, basis)) = winner {
        let basis = lifted_basis(hypotheses, name).unwrap_or(basis);
        object.insert("name".to_owned(), json!(name));
        object.insert("status".to_owned(), json!(status));
        object.insert("basis".to_owned(), json!(basis));
    } else if let Some((name, status)) = pattern_style {
        let basis = if idiom == Some(name) {
            IDIOM_BASIS
        } else {
            STYLE_PATTERN_BASIS
        };
        object.insert("name".to_owned(), json!(name));
        object.insert("status".to_owned(), json!(status));
        object.insert("basis".to_owned(), json!(basis));
    } else if deployment(hypotheses) {
        object.insert("name".to_owned(), json!("microservices"));
        object.insert("status".to_owned(), json!(rules::PATTERN_CANDIDATE));
        object.insert("basis".to_owned(), json!(DEPLOYMENT_BASIS));
    } else {
        object.insert("name".to_owned(), Value::Null);
        object.insert("status".to_owned(), json!(rules::UNMATCHED_STATUS));
        object.insert("basis".to_owned(), json!(rules::UNMATCHED_BASIS));
    }
    let winner_name = winner
        .map(|(name, _, _)| name)
        .or(pattern_style.map(|(name, _)| name));
    object.insert("also".to_owned(), also(hypotheses, winner_name));
    object.insert("organization".to_owned(), organization(hypotheses));
    object.insert(
        "idiom".to_owned(),
        idiom.map_or(Value::Null, |name| json!(name)),
    );
    value
}

fn deployment(hypotheses: &[Value]) -> bool {
    status_of(hypotheses, "microservices") == Some(rules::PATTERN_CANDIDATE)
}

fn pick(hypotheses: &[Value]) -> Option<(&'static str, &'static str, &'static str)> {
    for tier in rules::STATUS_RANK {
        for name in rules::STYLE_RANK {
            if status_of(hypotheses, name) == Some(tier.status) {
                return Some((*name, tier.status, tier.basis));
            }
        }
    }
    None
}

fn also(hypotheses: &[Value], winner: Option<&str>) -> Value {
    let mut rows = Vec::new();
    for name in rules::STYLE_RANK {
        if winner == Some(*name) {
            continue;
        }
        let Some(status) = status_of(hypotheses, name) else {
            continue;
        };
        if rules::STATUS_RANK.iter().any(|tier| tier.status == status) {
            let style = *name;
            rows.push(json!({"name": style, "status": status}));
        }
    }
    json!(rows)
}

fn organization(hypotheses: &[Value]) -> Value {
    let name = rules::ORGANIZATION;
    let status = status_of(hypotheses, name).unwrap_or(rules::UNMATCHED_STATUS);
    json!({"name": name, "status": status})
}

fn status_of<'a>(hypotheses: &'a [Value], name: &str) -> Option<&'a str> {
    hypotheses.iter().find(|item| item["name"] == name)?["status"].as_str()
}

fn closure() -> Value {
    let mut rows = Vec::new();
    for group in rules::groups() {
        for rule in group {
            let name = rule.name;
            let family = rule.group;
            let proof = rules::proof(rule.cues);
            rows.push(json!({
                "name": name,
                "group": family,
                "proof": proof
            }));
        }
    }
    json!(rows)
}

/// A style-level pattern names the repository only when it is proved or a
/// directory carries its name. One file named `plugin.rs` can nominate the
/// plugin pattern row; it does not make the repository a plugin architecture.
fn style_pattern<'a>(
    patterns: &'a [Value],
    directories: &BTreeSet<String>,
) -> Option<(&'a str, &'a str)> {
    for name in STYLE_PATTERNS {
        let Some(item) = patterns.iter().find(|item| item["name"] == *name) else {
            continue;
        };
        let status = item["status"].as_str()?;
        let directory = item["evidence"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|row| {
                matches!(row["cue"].as_str(), Some("segment" | "every"))
                    && row["match"]
                        .as_str()
                        .is_some_and(|name| directories.contains(&name.to_ascii_lowercase()))
            });
        if status == rules::PATTERN_SUPPORTED || (status == rules::PATTERN_CANDIDATE && directory) {
            return Some((*name, status));
        }
    }
    None
}

fn lifted_basis(hypotheses: &[Value], name: &str) -> Option<&'static str> {
    let signals =
        hypotheses.iter().find(|item| item["name"] == name)?["observed_signals"].as_array()?;
    if signals
        .iter()
        .any(|item| item["signal"] == "cross_directory_ports")
    {
        return Some("cross-directory ports point inward");
    }
    if signals.iter().any(|item| item["signal"] == "inward_core") {
        return Some("ports sit on an inward directory chain");
    }
    if signals
        .iter()
        .any(|item| item["signal"] == "inward_directory_chain")
    {
        return Some("directories form an inward chain");
    }
    None
}

fn health(
    style: &Value,
    patterns: &[Value],
    gaps: &[Value],
    smells: &[Value],
    uncontrolled: usize,
    sample: &[String],
) -> Value {
    let style_status = style["status"].as_str().unwrap_or(rules::UNMATCHED_STATUS);
    let proved = patterns
        .iter()
        .filter(|item| item["status"] == rules::PATTERN_SUPPORTED)
        .count();
    let named = patterns
        .iter()
        .filter(|item| item["status"] == rules::PATTERN_CANDIDATE)
        .count();
    let open = gaps.len();
    let status = if style_status == "CONTRADICTED" {
        "CONTRADICTED"
    } else if style_status == rules::PATTERN_SUPPORTED && open == 0 && smells.is_empty() {
        rules::PATTERN_SUPPORTED
    } else if style_status != rules::UNMATCHED_STATUS
        || proved > 0
        || named > 0
        || open > 0
        || !smells.is_empty()
    {
        rules::PATTERN_CANDIDATE
    } else {
        rules::UNMATCHED_STATUS
    };
    let basis = format!(
        "{style_status} style, {proved} proved, {named} named, {open} open, {uncontrolled} uncontrolled"
    );
    let mut pains = Vec::new();
    for gap in gaps.iter().take(4) {
        let kind = gap["kind"].as_str().unwrap_or("");
        let pattern = gap["pattern"].as_str().unwrap_or("");
        pains.push(format!("{kind} {pattern}"));
    }
    let mut value = json!({
        "status": status,
        "basis": basis,
        "style_status": style_status,
        "supported_patterns": proved,
        "candidate_patterns": named,
        "gaps": open,
        "uncontrolled": uncontrolled
    });
    if let Some(object) = value.as_object_mut() {
        object.insert("style".to_owned(), style["name"].clone());
        object.insert("pains".to_owned(), json!(pains));
        object.insert("smells".to_owned(), json!(smells));
        object.insert("uncontrolled_sample".to_owned(), json!(sample));
    }
    value
}
