//! Clone-family filtering and release-facing evidence.

use crate::engine::RepositoryState;
use blazingly_json::Value;
#[cfg(feature = "clone")]
use {
    super::paths::{PathClass, path_class},
    super::runtime::rust_cfg_test_lines,
    crate::operations::{optional_bool, optional_str, optional_u64},
    std::collections::{BTreeSet, HashMap},
    weavatrix_clone::{
        CloneConfig, CloneDetector, ClonePair, CloneReport, DetectionMode, RepositoryCloneDetector,
        Similarity,
    },
};

#[cfg(feature = "clone")]
mod depends;
#[cfg(feature = "clone")]
mod families;
#[cfg(feature = "clone")]
mod low_signal;
#[cfg(feature = "clone")]
mod render;
#[cfg(feature = "clone")]
mod repos;
#[cfg(feature = "clone")]
mod sources;
#[cfg(feature = "clone")]
mod spans;
#[cfg(feature = "clone")]
mod strings;
#[cfg(feature = "clone")]
mod threshold;

pub(in crate::operations) struct ServiceRepo {
    pub name: String,
    pub root: std::path::PathBuf,
}

#[cfg(feature = "clone")]
pub(in crate::operations) fn service_repos(
    value: &Value,
) -> Result<(Vec<ServiceRepo>, Vec<Value>), String> {
    let repos = repos::open_repositories(value)?;
    let links = depends::links(&repos);
    let listed = repos
        .into_iter()
        .map(|repo| ServiceRepo {
            name: repo.name,
            root: repo.root,
        })
        .collect();
    Ok((listed, links))
}

#[cfg(not(feature = "clone"))]
pub(in crate::operations) fn service_repos(
    _value: &Value,
) -> Result<(Vec<ServiceRepo>, Vec<Value>), String> {
    Err("clone capability is not compiled".to_owned())
}

#[cfg(feature = "clone")]
pub(in crate::operations) fn duplicates(
    state: &RepositoryState,
    args: &Value,
) -> Result<Value, String> {
    if args
        .get("repositories")
        .is_some_and(|value| !value.is_null())
    {
        return repos::across(state, args);
    }
    let detector = clone_detector(args)?;
    let mut report = RepositoryCloneDetector::new(detector)
        .detect(state.root())
        .map_err(|error| error.to_string())?;
    if optional_bool(args, "include_strings")?.unwrap_or(false) {
        merge(&mut report, string_payloads(state, detector)?);
    }
    // weavatrix-clone's own scan prunes nested build/dist/coverage by name;
    // the graph reads them, so they get a fragment pass of their own.
    let nested_files = match sources::nested_output_pass(state, detector)? {
        Some((nested, files)) => {
            report.statistics.source_files = report.statistics.source_files.saturating_add(files);
            report.statistics.verified_pairs = report
                .statistics
                .verified_pairs
                .saturating_add(nested.pairs.len());
            report.pairs.extend(nested.pairs);
            files
        }
        None => 0,
    };
    let CloneReport {
        families: raw_families,
        pairs: mut raw_pairs,
        statistics,
    } = report;
    // It also reads agent worktree copies, which the graph's policy prunes:
    // their pairs are dropped and counted, and a family is only comparable
    // when two of its members are outside them.
    let outside = |path: &str| crate::analyzer::scan_policy::excluded(path).is_none();
    let raw_family_count = raw_families
        .iter()
        .filter(|family| {
            family
                .members
                .iter()
                .filter(|site| outside(&site.path))
                .count()
                >= 2
        })
        .count();
    let before = raw_pairs.len();
    raw_pairs.retain(|pair| outside(&pair.left.path) && outside(&pair.right.path));
    let policy_pairs = before - raw_pairs.len();
    // Token windows start and end mid-line; report only the lines the match
    // covers completely so the evidence below survives a byte comparison.
    spans::trim_pairs(
        state.root(),
        &mut raw_pairs,
        &mut spans::SourceCache::default(),
    );
    let top = usize::try_from(optional_u64(args, "top_n")?.unwrap_or(15))
        .map_err(|_| "top_n is too large".to_owned())?;
    let visibility = Visibility {
        include_tests: optional_bool(args, "include_tests")?.unwrap_or(false),
        include_classified: optional_bool(args, "include_classified")?.unwrap_or(false),
    };
    let mut test_lines = HashMap::<String, BTreeSet<usize>>::new();
    let mut visible = |path: &str, start: u32, end: u32| {
        clone_location_visible(state, path, start, end, visibility, &mut test_lines)
    };
    let (mut pairs, suppressed_pairs) = visible_pairs(raw_pairs, &mut visible);
    let families = families::rebuild(&pairs);
    let suppressed_families = raw_family_count.saturating_sub(families.len());
    let (families, low_signal) = low_signal::suppress(state, args, families)?;
    let visible_pair_ids = families
        .iter()
        .flat_map(|family| family.pair_ids.iter().cloned())
        .collect::<BTreeSet<_>>();
    pairs.retain(|pair| visible_pair_ids.contains(&pair.id));
    let (families, pairs) = families::limit(families, pairs, top);
    let mut rendered = render::report(
        &statistics,
        &families,
        &pairs,
        top,
        suppressed_families,
        suppressed_pairs,
        low_signal,
    );
    render::policy_scope(&mut rendered, policy_pairs, nested_files);
    Ok(rendered)
}

/// Clone evidence over embedded string payloads, on the same thresholds.
#[cfg(feature = "clone")]
fn string_payloads(
    state: &RepositoryState,
    detector: CloneDetector,
) -> Result<CloneReport, String> {
    detector
        .detect(&strings::fragments(state))
        .map_err(|error| error.to_string())
}

/// Folds a second pass into the report the caller receives.
///
/// Families are rebuilt from the surviving pairs further down, so only the
/// pair set and the counts that describe the work done have to carry over.
#[cfg(feature = "clone")]
fn merge(report: &mut CloneReport, mut other: CloneReport) {
    report.pairs.append(&mut other.pairs);
    report.families.append(&mut other.families);
    report.statistics.source_tokens = report
        .statistics
        .source_tokens
        .saturating_add(other.statistics.tokens);
    report.statistics.candidate_pairs = report
        .statistics
        .candidate_pairs
        .saturating_add(other.statistics.candidate_pairs);
    report.statistics.verified_pairs = report
        .statistics
        .verified_pairs
        .saturating_add(other.statistics.verified_pairs);
}

#[cfg(feature = "clone")]
fn clone_detector(args: &Value) -> Result<CloneDetector, String> {
    let mode = match optional_str(args, "mode")?.unwrap_or("near_miss") {
        "strict" | "exact" => DetectionMode::Exact,
        "renamed" => DetectionMode::Renamed,
        "near_miss" => DetectionMode::NearMiss,
        other => {
            return Err(format!(
                "mode must be strict, exact, renamed, or near_miss; got {other}"
            ));
        }
    };
    let min_tokens = usize::try_from(optional_u64(args, "min_tokens")?.unwrap_or(50))
        .map_err(|_| "min_tokens is too large")?;
    CloneDetector::new(CloneConfig {
        mode,
        min_tokens,
        min_similarity: Similarity::from_permille(threshold::similarity_permille(args)?),
        ..CloneConfig::default()
    })
    .map_err(|error| error.to_string())
}

#[cfg(feature = "clone")]
fn visible_pairs(
    pairs: Vec<ClonePair>,
    visible: &mut impl FnMut(&str, u32, u32) -> bool,
) -> (Vec<ClonePair>, usize) {
    let before = pairs.len();
    let mut pairs = pairs
        .into_iter()
        .filter(|pair| {
            visible(
                &pair.left.path,
                pair.left.span.start_line,
                pair.left.span.end_line,
            ) && visible(
                &pair.right.path,
                pair.right.span.start_line,
                pair.right.span.end_line,
            )
        })
        .collect::<Vec<_>>();
    let suppressed = before.saturating_sub(pairs.len());
    pairs.sort_by_key(|pair| core::cmp::Reverse(pair.evidence.compared_tokens));
    (pairs, suppressed)
}

#[cfg(feature = "clone")]
#[derive(Clone, Copy)]
struct Visibility {
    include_tests: bool,
    include_classified: bool,
}

#[cfg(feature = "clone")]
fn clone_location_visible(
    state: &RepositoryState,
    path: &str,
    start: u32,
    end: u32,
    visibility: Visibility,
    test_lines: &mut HashMap<String, BTreeSet<usize>>,
) -> bool {
    let mut class = path_class(path);
    if class == PathClass::Product
        && std::path::Path::new(path)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("rs"))
    {
        let lines = test_lines.entry(path.to_owned()).or_insert_with(|| {
            std::fs::read_to_string(state.root().join(path))
                .map_or_else(|_| BTreeSet::new(), |source| rust_cfg_test_lines(&source))
        });
        if (start..=end).all(|line| lines.contains(&(line as usize))) {
            class = PathClass::Test;
        }
    }
    match class {
        PathClass::Product => true,
        PathClass::Test => visibility.include_tests,
        PathClass::Classified => visibility.include_classified,
    }
}

#[cfg(not(feature = "clone"))]
pub(in crate::operations) fn duplicates(
    _state: &RepositoryState,
    _args: &Value,
) -> Result<Value, String> {
    Err("clone capability is not compiled".to_owned())
}
