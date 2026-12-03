mod classify;

use blazingly_json::Value;
use std::fs;
use std::path::{Component, Path};

pub(super) use classify::{PathClass, path_class};

/// Reads one repository-relative file with canonical-path containment.
///
/// `label` names the argument the caller supplied, so a refusal points at the
/// input that caused it. Both the traversal check and the canonical prefix
/// check are needed: the first rejects an obvious escape, the second rejects
/// one that a symbolic link would otherwise hide.
pub(in crate::operations) fn read_contained(
    root: &Path,
    relative: &str,
    label: &str,
) -> Result<String, String> {
    let path = Path::new(relative);
    if path.is_absolute()
        || path.components().any(|part| {
            matches!(
                part,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(format!("{label} escapes repository: {relative}"));
    }
    let canonical_root =
        fs::canonicalize(root).map_err(|error| format!("{}: {error}", root.display()))?;
    let candidate = canonical_root.join(path);
    let canonical = fs::canonicalize(&candidate)
        .map_err(|error| format!("{}: {error}", candidate.display()))?;
    if !canonical.starts_with(&canonical_root) {
        return Err(format!("{label} escapes repository: {relative}"));
    }
    fs::read_to_string(&canonical).map_err(|error| format!("{}: {error}", canonical.display()))
}

/// One optional repository-relative file or directory supplied by a tool.
///
/// The returned scope uses graph-path separators and can therefore be shared
/// by tools without platform-specific prefix behaviour.
pub(in crate::operations) fn requested_path_scope(args: &Value) -> Result<Option<String>, String> {
    let Some(value) = args.get("path") else {
        return Ok(None);
    };
    let Some(raw) = value.as_str() else {
        return Err("path must be a string".to_owned());
    };
    let raw = raw.trim();
    if raw.is_empty() || Path::new(raw).is_absolute() {
        return Err("path must be a non-empty repository-relative file or directory".to_owned());
    }
    let mut normalized = raw.replace('\\', "/");
    while let Some(stripped) = normalized.strip_prefix("./") {
        normalized = stripped.to_owned();
    }
    normalized = normalized.trim_end_matches('/').to_owned();
    if normalized == "." {
        return Ok(None);
    }
    if normalized.is_empty() || normalized.split('/').any(|segment| segment == "..") {
        return Err("path must stay within the repository".to_owned());
    }
    Ok(Some(normalized))
}

/// Exact-file or directory-subtree matching over normalized graph paths.
pub(in crate::operations) fn path_is_in_scope(path: &str, scope: Option<&str>) -> bool {
    let Some(scope) = scope else {
        return true;
    };
    let normalized = path.replace('\\', "/");
    normalized == scope
        || normalized
            .strip_prefix(scope)
            .is_some_and(|remainder| remainder.starts_with('/'))
}

/// Whether a path's evidence is test or otherwise non-product.
pub(in crate::operations) fn is_non_product(path: &str) -> bool {
    path_class(path) != PathClass::Product
}

/// Whether a path names an executable test suite by its runner's naming
/// convention: Jest/Vitest scripts, Rust integration tests, Go and Python
/// test modules.
pub(in crate::operations) fn is_test_suite(path: &str) -> bool {
    let normalized = path.replace('\\', "/").to_ascii_lowercase();
    let file = normalized.rsplit('/').next().unwrap_or(normalized.as_str());
    let extension = Path::new(file)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default();
    let script_test = matches!(
        extension,
        "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts"
    ) && (Path::new(file)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .is_some_and(|stem| script_suite_stem(stem).is_some())
        || normalized.split('/').any(|part| part == "__tests__"));
    let rust_test = extension == "rs"
        && (normalized.starts_with("tests/")
            || normalized.contains("/tests/")
            || file.ends_with("_test.rs"));
    let go_test = file.ends_with("_test.go");
    let python_test = matches!(extension, "py" | "pyi")
        && (file.starts_with("test_") || file.ends_with("_test.py"));
    let swift_test =
        extension == "swift" && (file.ends_with("tests.swift") || file.ends_with("test.swift"));
    let native_test = matches!(extension, "c" | "cc" | "cpp" | "cxx")
        && Path::new(file)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .is_some_and(|stem| {
                stem.starts_with("test_") || stem.ends_with("_test") || stem.ends_with("_tests")
            });

    script_test || rust_test || go_test || python_test || swift_test || native_test
}

pub(in crate::operations) fn script_suite_stem(stem: &str) -> Option<&str> {
    [".test", ".spec", ".e2e", ".itest"]
        .into_iter()
        .find_map(|marker| {
            let (prefix, suffix) = stem.split_once(marker)?;
            (!prefix.is_empty() && (suffix.is_empty() || suffix.starts_with('.'))).then_some(prefix)
        })
}

/// Test-suite names plus directory conventions such as `tests/` and `__tests__`.
pub(in crate::operations) fn ranks_as_test(path: &str) -> bool {
    matches!(path_class(path), PathClass::Test) || is_test_suite(path)
}

/// Applies the `include_tests` and `include_classified` opt-ins to one path.
pub(in crate::operations) fn path_is_visible(path: &str, args: &Value) -> bool {
    let opted_in = |key: &str| args.get(key).and_then(Value::as_bool) == Some(true);
    match path_class(path) {
        PathClass::Product => true,
        PathClass::Test => opted_in("include_tests"),
        PathClass::Classified => opted_in("include_classified"),
    }
}
