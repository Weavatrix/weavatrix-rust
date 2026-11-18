//! Directory and title cues. A title match stays a candidate unless an implements edge lifts it.

use super::rules;
use super::scan::{self, Index};
use blazingly_json::Value;

#[path = "../surface.rs"]
pub(super) mod surface;

pub(super) fn push_segment(
    evidence: &mut Vec<Value>,
    index: &Index,
    names: &[&str],
) -> Option<bool> {
    for name in names {
        let Some(paths) = index.segments.get(&name.to_ascii_lowercase()) else {
            continue;
        };
        evidence.push(super::cues::cue_row("segment", name, paths, None));
        return Some(false);
    }
    None
}

pub(super) fn push_every(
    evidence: &mut Vec<Value>,
    index: &Index,
    groups: &[&[&str]],
) -> Option<bool> {
    let mut rows = Vec::new();
    for group in groups {
        let hit = group.iter().find_map(|name| {
            index
                .segments
                .get(&name.to_ascii_lowercase())
                .map(|paths| (*name, paths.clone()))
        })?;
        rows.push(hit);
    }
    for (name, paths) in rows {
        evidence.push(super::cues::cue_row("every", name, &paths, None));
    }
    Some(false)
}

pub(super) fn push_suffix(
    evidence: &mut Vec<Value>,
    index: &Index,
    names: &[&str],
    only: Option<&str>,
) -> Option<bool> {
    for name in names {
        let mut symbols = Vec::new();
        let mut paths = Vec::new();
        for hit in &index.symbols {
            if only.is_some_and(|label| hit.label != label)
                || !scan::label_has_suffix(&hit.label, name)
            {
                continue;
            }
            if !titled(&hit.kind) {
                continue;
            }
            if symbols.iter().any(|found| found == &hit.label) {
                continue;
            }
            if symbols.len() >= rules::EVIDENCE_CAP {
                break;
            }
            symbols.push(hit.label.clone());
            paths.push(hit.path.clone());
        }
        if symbols.is_empty() {
            continue;
        }
        let lifted = index.implemented.iter().any(|label| {
            only.is_none_or(|only| only == label) && scan::label_has_suffix(label, name)
        });
        evidence.push(super::cues::cue_row("suffix", name, &paths, Some(&symbols)));
        return Some(lifted);
    }
    None
}

pub(super) fn push_prefix(
    evidence: &mut Vec<Value>,
    index: &Index,
    names: &[&str],
    only: Option<&str>,
) -> Option<bool> {
    for name in names {
        let mut symbols = Vec::new();
        let mut paths = Vec::new();
        for hit in &index.symbols {
            if only.is_some_and(|label| hit.label != label && !struct_of(index, label, &hit.label))
            {
                continue;
            }
            if !titled(&hit.kind) || !scan::label_has_prefix(&hit.label, name) {
                continue;
            }
            if symbols.iter().any(|found| found == &hit.label)
                || symbols.len() >= rules::EVIDENCE_CAP
            {
                continue;
            }
            symbols.push(hit.label.clone());
            paths.push(hit.path.clone());
        }
        if symbols.is_empty() {
            continue;
        }
        evidence.push(super::cues::cue_row("prefix", name, &paths, Some(&symbols)));
        return Some(false);
    }
    None
}

fn titled(kind: &str) -> bool {
    matches!(kind, "trait" | "struct" | "enum" | "type_alias")
}

fn struct_of(index: &Index, trait_label: &str, struct_label: &str) -> bool {
    index.symbols.iter().any(|hit| {
        hit.kind == "struct"
            && hit.label == struct_label
            && index
                .impls
                .iter()
                .any(|item| item.trait_label == trait_label && item.source_path == hit.path)
    })
}
