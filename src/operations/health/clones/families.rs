//! Clone-family rebuilding after visibility and result-limit filtering.
//!
//! npm, Go, and Python manifest reads live here as well: `clones/` is already
//! at the ten-file cap, and those parsers share the Cargo scan in `depends`.

use super::depends::{Decl, Scan, bracket, dash_norm, keyed, unquote};
use blazingly_json::Value;
use std::collections::BTreeSet;
use weavatrix_clone::{CloneFamily, ClonePair, families_for_pairs};

pub(super) fn rebuild(pairs: &[ClonePair]) -> Vec<CloneFamily> {
    let mut families = families_for_pairs(pairs);
    sort_by_size(&mut families);
    families
}

pub(super) fn limit(
    mut families: Vec<CloneFamily>,
    mut pairs: Vec<ClonePair>,
    top: usize,
) -> (Vec<CloneFamily>, Vec<ClonePair>) {
    families.truncate(top);
    let selected_pair_ids = families
        .iter()
        .flat_map(|family| family.pair_ids.iter().cloned())
        .collect::<BTreeSet<_>>();
    pairs.retain(|pair| selected_pair_ids.contains(&pair.id));
    pairs.truncate(top);
    (rebuild(&pairs), pairs)
}

fn sort_by_size(families: &mut [CloneFamily]) {
    families.sort_by_key(|family| {
        core::cmp::Reverse(
            family
                .members
                .iter()
                .map(|member| {
                    usize::try_from(member.span.end_line.saturating_sub(member.span.start_line))
                        .unwrap_or(0)
                        + 1
                })
                .sum::<usize>(),
        )
    });
}

pub(super) fn read_npm(text: &str, scan: &mut Scan) {
    let Ok(value) = blazingly_json::from_str::<Value>(text) else {
        return;
    };
    if let Some(name) = value.get("name").and_then(Value::as_str) {
        scan.produced
            .insert("npm", name.trim().to_ascii_lowercase());
    }
    for section in [
        "dependencies",
        "devDependencies",
        "optionalDependencies",
        "peerDependencies",
    ] {
        let Some(table) = value.get(section).and_then(Value::as_object) else {
            continue;
        };
        for name in table.keys() {
            scan.decls.push(plain("npm", name));
        }
    }
}

pub(super) fn read_go(text: &str, scan: &mut Scan) {
    let mut inside = false;
    for raw in text.lines() {
        let line = raw.split("//").next().unwrap_or_default().trim();
        if let Some(rest) = line.strip_prefix("module ") {
            if let Some(module) = rest.split_whitespace().next() {
                scan.produced
                    .insert("go", unquote(module).to_ascii_lowercase());
            }
        } else if line.starts_with("require (") {
            inside = true;
        } else if inside && line.starts_with(')') {
            inside = false;
        } else if let Some(rest) = line.strip_prefix("require ") {
            push_go(rest, scan);
        } else if inside {
            push_go(line, scan);
        }
    }
}

fn push_go(line: &str, scan: &mut Scan) {
    let Some(module) = line.split_whitespace().next() else {
        return;
    };
    if !module.is_empty() && !module.starts_with(')') {
        scan.decls.push(plain("go", module));
    }
}

pub(super) fn read_python(text: &str, scan: &mut Scan) {
    let mut section = String::new();
    let mut inside = false;
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or_default().trim();
        if let Some(header) = bracket(line) {
            inside = false;
            section = header;
            continue;
        }
        if matches!(section.as_str(), "project" | "tool.poetry")
            && let Some(name) = keyed(line, "name")
        {
            scan.produced.insert("python", dash_norm(&name));
        }
        if section == "tool.poetry.dependencies" {
            if let Some((key, _)) = line.split_once('=') {
                let key = unquote(key.trim());
                if !key.is_empty() && !key.eq_ignore_ascii_case("python") {
                    scan.decls.push(plain("python", &key));
                }
            }
            continue;
        }
        if section == "project" && (inside || line.starts_with("dependencies")) {
            inside = !line.contains(']');
            for spec in quoted(line) {
                let name = spec
                    .split([' ', '[', '<', '>', '=', '!', '~', ';'])
                    .next()
                    .unwrap_or_default()
                    .trim();
                if !name.is_empty() {
                    scan.decls.push(plain("python", name));
                }
            }
        }
    }
}

fn quoted(line: &str) -> Vec<String> {
    let mut pieces = Vec::new();
    for quote in ['"', '\''] {
        pieces.extend(
            line.split(quote)
                .skip(1)
                .step_by(2)
                .filter(|part| !part.is_empty())
                .map(str::to_owned),
        );
    }
    pieces
}

fn plain(ecosystem: &'static str, package: &str) -> Decl {
    let package = unquote(package);
    let normalized = if ecosystem == "npm" || ecosystem == "go" {
        package.to_ascii_lowercase()
    } else {
        dash_norm(&package)
    };
    Decl {
        ecosystem,
        package,
        normalized,
        path_hits: None,
    }
}
