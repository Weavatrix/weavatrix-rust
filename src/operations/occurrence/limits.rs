//! Known extraction limits of a seed symbol.
//!
//! A completeness flag may say COMPLETE only when no bound cut the answer and
//! no known extraction limit applies to the seed. Each limit named here is
//! read from the graph or from source files the graph already ties to the
//! seed, so it can be checked against those files:
//! - `receiver_calls_partial`: a Rust method. `receiver.method()` calls are
//!   resolved only partially, so callers and references can be missing.
//! - `same_name_twin`: another declaration of the same kind and name in the
//!   same file, such as a `#[cfg]` twin. Callers may be attributed to one twin
//!   or to neither.
//! - `unlinked_call_sites`: the seed's own file calls the seed by name on a
//!   line that no graph edge records, such as a call inside a macro body or
//!   from an in-file test module that imports it through `use super::name`.
//! - `unlisted_use_imports` (references only): a `use` declaration naming the
//!   seed, in its own file or in a file that references it, is not a row.

use super::scan::{call_lines, use_lines};
use crate::engine::RepositoryState;
use blazingly_json::{Value, json};
use std::collections::BTreeSet;
use weavatrix_graph::{Node, NodeIndex, NodeKind};

/// Evidence sites listed per limit; the count is always exact.
const LISTED_SITES: usize = 8;

/// The limits whose evidence is a list of `file:line` sites.
const SITE_LIMITS: [&str; 2] = ["unlinked_call_sites", "unlisted_use_imports"];

#[derive(Default)]
pub(crate) struct SeedLimits {
    names: BTreeSet<&'static str>,
    sites: Vec<(&'static str, String)>,
}

impl SeedLimits {
    /// The limits that apply to these seeds. `calls` says whether the answer
    /// depends on call edges; without them none of these limits applies.
    pub(crate) fn of(state: &RepositoryState, seeds: &[NodeIndex], calls: bool) -> Self {
        let mut limits = Self::default();
        if !calls {
            return limits;
        }
        for seed in seeds {
            limits.add(state, *seed);
        }
        limits
    }

    fn add(&mut self, state: &RepositoryState, seed: NodeIndex) {
        let Some(node) = code_symbol(state, seed) else {
            return;
        };
        if has_twin(state, node) {
            self.names.insert("same_name_twin");
        }
        if node.language.as_deref() != Some("rust") {
            return;
        }
        let method = node.kind == NodeKind::Method;
        if method {
            self.names.insert("receiver_calls_partial");
        }
        if method || node.kind == NodeKind::Function {
            let file = node.span.as_ref().map_or("", |span| span.file.as_str());
            let covered = covered_lines(state, seed, file);
            let declared = node.span.as_ref().map_or(0, |span| span.start.line);
            let lines = read(state, file)
                .map(|text| call_lines(&text, node.label.as_str(), method))
                .unwrap_or_default();
            for line in lines {
                if line != declared && !covered.contains(&line) {
                    self.push("unlinked_call_sites", file, line);
                }
            }
        }
    }

    /// Adds `use` declarations that name a Rust seed, read from its own file
    /// and from every file that already references it.
    pub(crate) fn with_use_imports(mut self, state: &RepositoryState, seed: NodeIndex) -> Self {
        let Some(node) = code_symbol(state, seed) else {
            return self;
        };
        if node.language.as_deref() != Some("rust") {
            return self;
        }
        let mut files = state
            .graph()
            .incoming_at(seed)
            .filter_map(|edge| edge.provenance.span.as_ref())
            .map(|span| super::path::normalize(&span.file))
            .collect::<BTreeSet<_>>();
        if let Some(span) = node.span.as_ref() {
            files.insert(super::path::normalize(&span.file));
        }
        for file in files {
            let lines = read(state, &file)
                .map(|text| use_lines(&text, node.label.as_str()))
                .unwrap_or_default();
            for line in lines {
                self.push("unlisted_use_imports", &file, line);
            }
        }
        self
    }

    fn push(&mut self, limit: &'static str, file: &str, line: u32) {
        self.names.insert(limit);
        let site = format!("{}:{line}", super::path::normalize(file));
        self.sites.push((limit, site));
    }

    /// Keeps the evidence sites (`file:line`) that `keep` accepts, such as the
    /// ones an answer does not already list as rows.
    pub(crate) fn retain_sites(&mut self, keep: impl Fn(&str) -> bool) {
        self.sites.retain(|(_, site)| keep(site));
        for limit in SITE_LIMITS {
            if !self.sites.iter().any(|(name, _)| *name == limit) {
                self.names.remove(limit);
            }
        }
    }

    /// Writes the limits next to the completeness flag at `flag`. A cut by a
    /// bound and a known extraction limit both make the flag INCOMPLETE, and
    /// `limits` names each one; a walk's own `stop_reason` still says whether
    /// a bound stopped it. Nothing is written when there is neither.
    pub(crate) fn annotate(&self, report: &mut Value, flag: &str, cuts: &[&str]) {
        if cuts.is_empty() && self.names.is_empty() {
            return;
        }
        let Some(object) = report.as_object_mut() else {
            return;
        };
        object.insert(flag.to_owned(), json!("INCOMPLETE"));
        let mut limits = cuts.iter().map(|cut| (*cut).to_owned()).collect::<Vec<_>>();
        limits.extend(self.names.iter().map(|name| (*name).to_owned()));
        object.insert("limits".to_owned(), json!(limits));
        for limit in SITE_LIMITS {
            let sites = self
                .sites
                .iter()
                .filter(|(name, _)| *name == limit)
                .map(|(_, site)| site.as_str())
                .collect::<Vec<_>>();
            if !sites.is_empty() {
                object.insert(
                    limit.to_owned(),
                    json!({
                        "count": sites.len(),
                        "listed": sites.iter().take(LISTED_SITES).collect::<Vec<_>>()
                    }),
                );
            }
        }
    }
}

/// The seed as a declared code symbol with a source span; files, modules,
/// packages and the repository carry no symbol limits.
fn code_symbol(state: &RepositoryState, seed: NodeIndex) -> Option<&Node> {
    let node = state.graph().node_at(seed)?;
    node.span.as_ref()?;
    (!matches!(
        node.kind,
        NodeKind::File | NodeKind::Repository | NodeKind::Package | NodeKind::Module
    ))
    .then_some(node)
}

fn has_twin(state: &RepositoryState, node: &Node) -> bool {
    let Some(file) = node.span.as_ref().map(|span| span.file.as_str()) else {
        return false;
    };
    state.graph().nodes().iter().any(|other| {
        other.id != node.id
            && other.kind == node.kind
            && other.label == node.label
            && other.span.as_ref().is_some_and(|span| span.file == file)
    })
}

/// Lines of `file` that an incoming edge of the seed records.
fn covered_lines(state: &RepositoryState, seed: NodeIndex, file: &str) -> BTreeSet<u32> {
    let file = super::path::normalize(file);
    state
        .graph()
        .incoming_at(seed)
        .filter_map(|edge| edge.provenance.span.as_ref())
        .filter(|at| super::path::normalize(&at.file) == file)
        .map(|at| at.start.line)
        .collect()
}

fn read(state: &RepositoryState, file: &str) -> Option<String> {
    let path = super::repo_relative_file(state.root(), file).ok()?;
    std::fs::read_to_string(path).ok()
}
