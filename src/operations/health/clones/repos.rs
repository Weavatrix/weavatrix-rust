//! Clone families and package links across the repositories named by the caller.

use super::super::paths::{PathClass, path_class};
use super::depends::{Repo, links};
use super::low_signal::{LowSignalSuppression, is_boilerplate};
use super::sources::MARK;
use crate::engine::RepositoryState;
use crate::operations::{optional_bool, optional_u64};
use blazingly_json::Value;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use weavatrix_clone::ClonePair;

pub(super) fn across(_state: &RepositoryState, args: &Value) -> Result<Value, String> {
    let repos = open_repositories(args.get("repositories").unwrap_or(&Value::Null))?;
    let declarative = optional_bool(args, "include_declarative")?.unwrap_or(true);
    let include_tests = optional_bool(args, "include_tests")?.unwrap_or(false);
    let include_classified = optional_bool(args, "include_classified")?.unwrap_or(false);
    let top = usize::try_from(optional_u64(args, "top_n")?.unwrap_or(15))
        .map_err(|_| "top_n is too large".to_owned())?;
    let (fragments, files) = super::sources::collect(&repos, declarative);
    let mut detected = super::clone_detector(args)?
        .detect(&fragments)
        .map_err(|error| error.to_string())?;
    detected.statistics.source_files = files;
    detected.statistics.source_tokens = detected.statistics.tokens;
    let raw_families = detected.families.len();
    let pairs = retarget(&repos, detected.pairs);
    let mut tests = HashMap::<String, BTreeSet<usize>>::new();
    let (mut pairs, suppressed_pairs) = super::visible_pairs(pairs, &mut |path, start, end| {
        site_visible(
            &repos,
            path,
            start,
            end,
            include_tests,
            include_classified,
            &mut tests,
        )
    });
    let families = super::families::rebuild(&pairs);
    let suppressed_families = raw_families.saturating_sub(families.len());
    let (families, boilerplate) = drop_boilerplate(args, families)?;
    let visible_ids = families
        .iter()
        .flat_map(|family| family.pair_ids.iter().cloned())
        .collect::<BTreeSet<_>>();
    pairs.retain(|pair| visible_ids.contains(&pair.id));
    let (families, pairs) = super::families::limit(families, pairs, top);
    let mut report = super::render::report(
        &detected.statistics,
        &families,
        &pairs,
        top,
        suppressed_families,
        suppressed_pairs,
        LowSignalSuppression {
            boilerplate,
            declarative: 0,
        },
    );
    super::render::annotate(&mut report, &repos, links(&repos));
    Ok(report)
}

pub(super) fn open_repositories(value: &Value) -> Result<Vec<Repo>, String> {
    let items = value
        .as_array()
        .ok_or_else(|| "repositories must be an array".to_owned())?;
    if items.is_empty() {
        return Err("repositories must not be empty".to_owned());
    }
    if items.len() > 8 {
        return Err("repositories accepts at most 8".to_owned());
    }
    let mut drafted = Vec::with_capacity(items.len());
    let mut seen = BTreeSet::new();
    for (index, item) in items.iter().enumerate() {
        let path = item
            .as_str()
            .or_else(|| item.get("path").and_then(Value::as_str))
            .ok_or_else(|| "repository path must be a string or an object with path".to_owned())?;
        let root = std::fs::canonicalize(path)
            .map_err(|_| format!("repository is not a directory: {path}"))?;
        if !root.is_dir() {
            return Err(format!("repository is not a directory: {path}"));
        }
        if !seen.insert(root.clone()) {
            return Err(format!("repository is listed more than once: {path}"));
        }
        drafted.push((requested_name(item, index, &root)?, root));
    }
    Ok(disambiguate(drafted))
}

fn requested_name(item: &Value, index: usize, root: &Path) -> Result<String, String> {
    if let Some(name) = item.get("name") {
        let name = name
            .as_str()
            .ok_or_else(|| "repository.name must be a string".to_owned())?;
        if !name.trim().is_empty() {
            return Ok(name.trim().to_owned());
        }
    }
    Ok(root
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .map_or_else(|| format!("repository-{index}"), str::to_owned))
}

fn disambiguate(drafted: Vec<(String, PathBuf)>) -> Vec<Repo> {
    let mut used = BTreeSet::new();
    drafted
        .into_iter()
        .map(|(name, root)| Repo {
            name: unique_name(&name, &mut used),
            root,
        })
        .collect()
}

fn unique_name(name: &str, used: &mut BTreeSet<String>) -> String {
    if used.insert(name.to_owned()) {
        return name.to_owned();
    }
    let mut suffix = 2_u32;
    loop {
        let candidate = format!("{name}-{suffix}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        suffix = suffix.saturating_add(1);
        if suffix == u32::MAX {
            return format!("{name}-{}", used.len());
        }
    }
}

fn retarget(repos: &[Repo], mut pairs: Vec<ClonePair>) -> Vec<ClonePair> {
    let mut caches = (0..repos.len())
        .map(|_| super::spans::SourceCache::default())
        .collect::<Vec<_>>();
    for pair in &mut pairs {
        retarget_one(&mut pair.left, repos, &mut caches);
        retarget_one(&mut pair.right, repos, &mut caches);
    }
    pairs
}

fn retarget_one(
    location: &mut weavatrix_clone::CloneLocation,
    repos: &[Repo],
    caches: &mut [super::spans::SourceCache],
) {
    let Some((index, relative)) = location.path.split_once(MARK) else {
        return;
    };
    let Ok(index) = index.parse::<usize>() else {
        return;
    };
    let Some(repo) = repos.get(index) else {
        return;
    };
    location.path = relative.to_owned();
    super::spans::trim_one(&repo.root, location, &mut caches[index]);
    let relative = location.path.replace('\\', "/");
    location.path = format!("{}{MARK}{relative}", repo.name);
}

fn site_visible(
    repos: &[Repo],
    path: &str,
    start: u32,
    end: u32,
    include_tests: bool,
    include_classified: bool,
    tests: &mut HashMap<String, BTreeSet<usize>>,
) -> bool {
    let relative = path.split(MARK).nth(1).unwrap_or(path);
    let mut class = path_class(relative);
    let rust = Path::new(relative)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("rs"));
    if class == PathClass::Product && rust {
        let lines = tests
            .entry(path.to_owned())
            .or_insert_with(|| cfg_lines(repos, path));
        let covered =
            (start..=end).all(|line| lines.contains(&usize::try_from(line).unwrap_or(usize::MAX)));
        if covered {
            class = PathClass::Test;
        }
    }
    match class {
        PathClass::Product => true,
        PathClass::Test => include_tests,
        PathClass::Classified => include_classified,
    }
}

fn cfg_lines(repos: &[Repo], tagged: &str) -> BTreeSet<usize> {
    let Some((name, relative)) = tagged.split_once(MARK) else {
        return BTreeSet::new();
    };
    let Some(repo) = repos.iter().find(|repo| repo.name == name) else {
        return BTreeSet::new();
    };
    std::fs::read_to_string(repo.root.join(relative))
        .map(|source| super::super::runtime::rust_cfg_test_lines(&source))
        .unwrap_or_default()
}

fn drop_boilerplate(
    args: &Value,
    families: Vec<weavatrix_clone::CloneFamily>,
) -> Result<(Vec<weavatrix_clone::CloneFamily>, usize), String> {
    if optional_bool(args, "include_boilerplate")?.unwrap_or(false) {
        return Ok((families, 0));
    }
    let before = families.len();
    let families = families
        .into_iter()
        .filter(|family| {
            !family
                .members
                .iter()
                .all(|member| is_boilerplate(&member.path))
        })
        .collect::<Vec<_>>();
    let removed = before.saturating_sub(families.len());
    Ok((families, removed))
}
