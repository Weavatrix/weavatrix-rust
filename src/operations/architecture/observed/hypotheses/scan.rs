//! Graph facts the rule table can see. No pattern names live here.

use super::rules;
use crate::engine::RepositoryState;
use crate::operations::health::is_non_product;
use crate::operations::node_path;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct Index {
    pub segments: BTreeMap<String, Vec<String>>,
    pub symbols: Vec<Hit>,
    pub languages: BTreeSet<String>,
    pub directories: BTreeSet<String>,
    pub files: BTreeMap<String, SourceFile>,
    pub import_lines: Vec<(String, u32)>,
    pub implemented: BTreeSet<String>,
    pub methods: BTreeMap<String, BTreeSet<String>>,
    pub impls: Vec<Impl>,
    pub refs: Vec<Link>,
    pub imports: BTreeMap<String, BTreeSet<String>>,
    pub endpoints: BTreeSet<String>,
}

pub(super) struct SourceFile {
    pub language: String,
    pub lines: u64,
}

pub(super) struct Hit {
    pub label: String,
    pub path: String,
    pub kind: String,
    pub line: u32,
}

pub(super) struct Impl {
    pub trait_label: String,
    pub trait_path: String,
    pub source_path: String,
}

pub(super) struct Link {
    pub from_path: String,
    pub from_kind: String,
    pub from_label: String,
    pub to_path: String,
    pub to_kind: String,
    pub to_label: String,
}

struct Fact {
    kind: String,
    label: String,
    path: String,
    language: String,
    line: u32,
}

pub(super) fn build(state: &RepositoryState) -> Index {
    let facts = facts(state);
    // The YAML adapter tags every YAML file `kubernetes`; only a file that
    // yielded a resource is one. A workflow or a Dify app is plain YAML.
    let manifests = facts
        .values()
        .filter(|fact| fact.kind == "kubernetes_resource")
        .map(|fact| fact.path.as_str())
        .collect::<BTreeSet<_>>();
    let mut index = Index::default();
    for fact in facts.values() {
        if fact.kind == "file" {
            remember(&mut index.segments, &fact.path);
            remember_directories(&mut index.directories, &fact.path);
            let language =
                if fact.language == "kubernetes" && !manifests.contains(fact.path.as_str()) {
                    "yaml"
                } else {
                    fact.language.as_str()
                };
            if !language.is_empty() {
                index.languages.insert(language.to_owned());
            }
            index.files.insert(
                fact.path.clone(),
                SourceFile {
                    language: language.to_owned(),
                    lines: file_lines(state, &fact.path),
                },
            );
            continue;
        }
        if fact.kind == "endpoint" {
            index.endpoints.insert(fact.path.clone());
        }
        if rules::SYMBOL_KINDS.contains(&fact.kind.as_str())
            || fact.kind == "static"
            || fact.kind == "constant"
        {
            index.symbols.push(Hit {
                label: fact.label.clone(),
                path: fact.path.clone(),
                kind: fact.kind.clone(),
                line: fact.line,
            });
        }
    }
    relate(&mut index, state, &facts);
    super::infer::structural(&mut index);
    index
}

fn facts(state: &RepositoryState) -> BTreeMap<String, Fact> {
    let mut facts = BTreeMap::new();
    for node in state.graph().nodes() {
        let path = if node.kind.as_str() == "file" {
            node.label.as_str().replace('\\', "/")
        } else {
            let Some(path) = node_path(node) else {
                continue;
            };
            path.replace('\\', "/")
        };
        if !product(&path) {
            continue;
        }
        let language = node.language.clone().unwrap_or_default();
        let line = node.span.as_ref().map_or(0, |span| span.start.line);
        facts.insert(
            node.id.as_str().to_owned(),
            Fact {
                kind: node.kind.as_str().to_owned(),
                label: node.label.as_str().to_owned(),
                path,
                language,
                line,
            },
        );
    }
    facts
}

fn relate(index: &mut Index, state: &RepositoryState, facts: &BTreeMap<String, Fact>) {
    for edge in state.graph().edges() {
        let Some(source) = facts.get(edge.source.as_str()) else {
            continue;
        };
        let Some(target) = facts.get(edge.target.as_str()) else {
            continue;
        };
        match edge.kind.as_str() {
            rules::IMPLEMENTS if target.kind == "trait" => {
                index.implemented.insert(target.label.clone());
                index.impls.push(Impl {
                    trait_label: target.label.clone(),
                    trait_path: target.path.clone(),
                    source_path: source.path.clone(),
                });
            }
            "references" => index.refs.push(Link {
                from_path: source.path.clone(),
                from_kind: source.kind.clone(),
                from_label: source.label.clone(),
                to_path: target.path.clone(),
                to_kind: target.kind.clone(),
                to_label: target.label.clone(),
            }),
            "method" => {
                index
                    .methods
                    .entry(source.label.clone())
                    .or_default()
                    .insert(target.label.clone());
            }
            "imports" => {
                index
                    .imports
                    .entry(source.path.clone())
                    .or_default()
                    .insert(target.label.clone());
                if let Some(span) = &edge.provenance.span {
                    index
                        .import_lines
                        .push((source.path.clone(), span.start.line));
                }
            }
            _ => {}
        }
    }
}

pub(super) fn label_has_suffix(label: &str, suffix: &str) -> bool {
    let token = label.rsplit([':', '.', '/', '\\']).next().unwrap_or(label);
    let word = token.rsplit(['_', '-']).next().unwrap_or(token);
    let lower_word = word.to_ascii_lowercase();
    let lower_suffix = suffix.to_ascii_lowercase();
    if lower_word == lower_suffix {
        return true;
    }
    let Some(start) = lower_word.len().checked_sub(lower_suffix.len()) else {
        return false;
    };
    lower_word.ends_with(&lower_suffix)
        && word
            .as_bytes()
            .get(start)
            .is_some_and(u8::is_ascii_uppercase)
}

pub(super) fn label_has_prefix(label: &str, prefix: &str) -> bool {
    let token = label.rsplit([':', '.', '/', '\\']).next().unwrap_or(label);
    let word = token.split(['_', '-']).next().unwrap_or(token);
    let lower_word = word.to_ascii_lowercase();
    let lower_prefix = prefix.to_ascii_lowercase();
    if lower_word == lower_prefix {
        return true;
    }
    lower_word.starts_with(&lower_prefix)
        && word
            .as_bytes()
            .get(lower_prefix.len())
            .is_some_and(u8::is_ascii_uppercase)
}

fn product(path: &str) -> bool {
    !is_non_product(path) && !path.starts_with(".weavatrix/")
}

fn file_lines(state: &RepositoryState, path: &str) -> u64 {
    crate::operations::health::paths::read_contained(state.root(), path, "architecture source path")
        .map_or(0, |text| physical_lines(&text))
}

fn physical_lines(text: &str) -> u64 {
    if text.is_empty() {
        return 0;
    }
    let newlines = text.bytes().filter(|byte| *byte == b'\n').count() as u64;
    if text.ends_with('\n') {
        newlines
    } else {
        newlines + 1
    }
}

fn remember_directories(directories: &mut BTreeSet<String>, path: &str) {
    let mut parts = path
        .split('/')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    parts.pop();
    for part in parts {
        directories.insert(part.to_ascii_lowercase());
    }
}

fn remember(segments: &mut BTreeMap<String, Vec<String>>, path: &str) {
    let mut parts = path
        .split('/')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    if let Some(file) = parts.pop() {
        let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
        push_part(segments, stem, path);
    }
    for part in parts {
        push_part(segments, part, path);
    }
}

fn push_part(segments: &mut BTreeMap<String, Vec<String>>, name: &str, path: &str) {
    let paths = segments.entry(name.to_ascii_lowercase()).or_default();
    if paths.len() < rules::EVIDENCE_CAP && !paths.iter().any(|found| found == path) {
        paths.push(path.to_owned());
    }
}
