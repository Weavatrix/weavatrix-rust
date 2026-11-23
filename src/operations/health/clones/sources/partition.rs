//! Repository-detector runs that read only the graph's files.
//!
//! `RepositoryCloneDetector` walks a root with its own scanner and only its
//! standard skip list; it takes neither a file list nor extra rules. On a
//! repository root that holds agent worktree copies Git excludes only through
//! `.git/info/exclude`, it read every copy: the default call hit the
//! candidate limit, and exact-window pairs, paired from the first copy by
//! path, were all inside the copies. Nothing is written to work around it.
//! The detector's own walk is replayed with the same scanner settings, and
//! the detector runs on the largest directories whose walk reads nothing the
//! graph does not read. A clean repository is one run at its root, exactly as
//! before. Graph files no such directory covers are "loose": they, and pairs
//! that cross two runs, come from the function-fragment pass.

use crate::engine::RepositoryState;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;
use weavatrix_clone::{
    CloneDetector, CloneLocation, CloneReport, RepositoryCloneDetector, RepositoryOptions,
};
use weavatrix_scan::{ScanOptions, Scanner};

/// Below this depth a dirty directory's files are all compared by fragment.
const MAX_DEPTH: usize = 8;

/// Where the repository detector runs, and what it leaves to fragments.
pub(in crate::operations::health::clones) struct Plan {
    /// Repository-relative run roots; `""` is the repository root.
    pub(in crate::operations::health::clones) roots: Vec<String>,
    /// Graph files no run covers.
    pub(in crate::operations::health::clones) loose: BTreeSet<String>,
}

impl Plan {
    /// The run that read `path`, if one did.
    pub(in crate::operations::health::clones) fn root_of(&self, path: &str) -> Option<&str> {
        self.roots
            .iter()
            .map(String::as_str)
            .filter(|root| {
                root.is_empty()
                    || path
                        .strip_prefix(root)
                        .is_some_and(|rest| rest.starts_with('/'))
            })
            .max_by_key(|root| root.len())
    }
}

pub(in crate::operations::health::clones) fn plan(state: &RepositoryState) -> Result<Plan, String> {
    let graph = state
        .scan_report()
        .files
        .iter()
        .map(|file| file.relative.replace('\\', "/"))
        .collect::<BTreeSet<_>>();
    let mut plan = Plan {
        roots: Vec::new(),
        loose: BTreeSet::new(),
    };
    cover(state.root(), "", &graph, &mut plan, 0)?;
    Ok(plan)
}

fn cover(
    root: &Path,
    directory: &str,
    graph: &BTreeSet<String>,
    plan: &mut Plan,
    depth: usize,
) -> Result<(), String> {
    let walked = detector_walk(root, directory)?;
    if walked.iter().all(|path| graph.contains(path)) {
        if !walked.is_empty() {
            plan.roots.push(directory.to_owned());
        }
        return Ok(());
    }
    let mut children = BTreeSet::new();
    for path in walked.iter().filter(|path| graph.contains(*path)) {
        let rest = if directory.is_empty() {
            path.as_str()
        } else {
            &path[directory.len() + 1..]
        };
        match rest.split_once('/') {
            Some((child, _)) if depth < MAX_DEPTH => {
                children.insert(join(directory, child));
            }
            _ => {
                plan.loose.insert(path.clone());
            }
        }
    }
    for child in children {
        cover(root, &child, graph, plan, depth + 1)?;
    }
    Ok(())
}

/// The files `RepositoryCloneDetector` reads under `directory`, replayed with
/// its scanner settings: default ignore files, the standard skip list, its
/// extensions and byte limit. Paths are repository-relative.
fn detector_walk(root: &Path, directory: &str) -> Result<BTreeSet<String>, String> {
    let defaults = RepositoryOptions::default();
    let mut options = ScanOptions::default()
        .with_extensions(&defaults.extensions)
        .metadata_only()
        .selected_files_only();
    options.max_file_bytes = defaults.max_file_bytes;
    let report = Scanner::new(root.join(directory))
        .options(options)
        .scan()
        .map_err(|error| format!("clone scope walk of {directory:?}: {error}"))?;
    Ok(report
        .files
        .into_iter()
        .map(|file| join(directory, &file.relative.replace('\\', "/")))
        .collect())
}

/// Every planned run, merged into one report with repository paths.
pub(in crate::operations::health::clones) fn runs(
    state: &RepositoryState,
    detector: CloneDetector,
    plan: &Plan,
) -> Result<CloneReport, String> {
    let mut merged = CloneReport::default();
    for prefix in &plan.roots {
        let report = RepositoryCloneDetector::new(detector)
            .detect(state.root().join(prefix))
            .map_err(super::super::clone_error)?;
        absorb(&mut merged, report, prefix);
    }
    Ok(merged)
}

fn absorb(merged: &mut CloneReport, report: CloneReport, prefix: &str) {
    let into = &mut merged.statistics;
    let from = report.statistics;
    into.source_files = into.source_files.saturating_add(from.source_files);
    into.source_tokens = into.source_tokens.saturating_add(from.source_tokens);
    into.candidate_pairs = into.candidate_pairs.saturating_add(from.candidate_pairs);
    into.verified_pairs = into.verified_pairs.saturating_add(from.verified_pairs);
    into.suppressed_buckets = into
        .suppressed_buckets
        .saturating_add(from.suppressed_buckets);
    into.suppressed_exact_buckets = into
        .suppressed_exact_buckets
        .saturating_add(from.suppressed_exact_buckets);
    merged.families.extend(report.families);
    merged
        .pairs
        .extend(report.pairs.into_iter().map(|mut pair| {
            if !prefix.is_empty() {
                relocate(&mut pair.left, prefix);
                relocate(&mut pair.right, prefix);
                // Two runs can report the same relative paths; keep ids distinct.
                let digest = Sha256::digest(format!("{}\0{prefix}", pair.id).as_bytes());
                let hex = digest[..16].iter().fold(String::new(), |mut hex, byte| {
                    let _ = write!(hex, "{byte:02x}");
                    hex
                });
                pair.id = format!("wvxclone:v1:pair:{hex}");
            }
            pair
        }));
}

fn relocate(location: &mut CloneLocation, prefix: &str) {
    location.path = join(prefix, &location.path.replace('\\', "/"));
    location.fragment_id = join(prefix, &location.fragment_id);
}

fn join(directory: &str, name: &str) -> String {
    if directory.is_empty() {
        name.to_owned()
    } else {
        format!("{directory}/{name}")
    }
}
