//! The path-only product classifier: production, test, or other non-product.

use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::operations::health) enum PathClass {
    Product,
    Test,
    Classified,
}

/// Directory and file names that hold test code or test inputs.
const TEST_NAMES: &[&str] = &[
    "__test__",
    "__tests__",
    "test",
    "tests",
    "e2e",
    "spec",
    "specs",
    "testdata",
    "test_data",
    "test-data",
];

/// Classifies repository evidence as production, test, or other non-product.
pub(in crate::operations::health) fn path_class(path: &str) -> PathClass {
    let lower = path.to_ascii_lowercase();
    let segments = lower.split(['/', '\\']).collect::<Vec<_>>();
    let has = |names: &[&str]| segments.iter().any(|segment| names.contains(segment));
    if has(TEST_NAMES) {
        return PathClass::Test;
    }
    let file = segments.last().copied().unwrap_or_default();
    if [
        ".test.", ".tests.", ".spec.", ".itest.", ".e2e.", "_test.", "_spec.",
    ]
    .iter()
    .any(|marker| file.contains(marker))
    {
        return PathClass::Test;
    }
    // Editors, language services and test/build tools load these files by
    // convention. They remain part of the lossless repository inventory, but
    // the application never imports them as production modules.
    if is_tool_configuration(&segments, file) {
        return PathClass::Classified;
    }
    if is_result_data(&segments, file) {
        return PathClass::Classified;
    }
    let segments = rust_module_aware(segments, file);
    let has = |names: &[&str]| segments.iter().any(|segment| names.contains(segment));
    // CI and packaging descriptors are executed by a platform, never imported.
    if segments.first() == Some(&".github")
        || segments.first() == Some(&".gitlab")
        || has(&["ci", "workflows", ".circleci", "deploy", "k8s", "helm"])
        || matches!(
            file,
            "package.json"
                | "package-lock.json"
                | "pnpm-lock.yaml"
                | "yarn.lock"
                | "cargo.toml"
                | "cargo.lock"
                | "pyproject.toml"
                | "requirements.txt"
                | "go.mod"
                | "go.sum"
                | "pom.xml"
                | "build.gradle"
                | "build.gradle.kts"
                | "settings.gradle"
                | "settings.gradle.kts"
        )
    {
        return PathClass::Classified;
    }
    if is_auxiliary_content(&segments, file) {
        return PathClass::Classified;
    }
    PathClass::Product
}

/// Measurement output kept in the repository: data files (`.json`, `.csv`,
/// `.txt`, ...) under a benchmark or results directory outside `src/`.
/// `benchmark-results/rust-real.json` is a record of a run, not a module.
fn is_result_data(segments: &[&str], file: &str) -> bool {
    const DATA: &[&str] = &["json", "jsonl", "ndjson", "csv", "tsv", "txt", "log"];
    let data = Path::new(file)
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|extension| DATA.contains(&extension));
    let directories = &segments[..segments.len().saturating_sub(1)];
    data && !directories.contains(&"src")
        && directories.iter().any(|segment| {
            let first = segment
                .split(|character: char| !character.is_ascii_alphanumeric())
                .next()
                .unwrap_or_default();
            matches!(
                first,
                "bench" | "benches" | "benchmark" | "benchmarks" | "result" | "results"
            ) || segment.ends_with("-results")
                || segment.ends_with("_results")
        })
}

/// Below a Rust crate's `src/` every directory is a module path, and Cargo
/// never writes CI, docs, script or build output there: `src/operations/ci/`
/// is product code. Those location names are dropped below `src/`, so only
/// content names (`generated`, `mock`, ...) still classify a Rust module.
fn rust_module_aware<'a>(segments: Vec<&'a str>, file: &str) -> Vec<&'a str> {
    const LOCATIONS: &str = "build ci deploy dist docs helm k8s script scripts temp workflows";
    let last = segments.len().saturating_sub(1);
    match segments[..last]
        .iter()
        .position(|segment| *segment == "src")
    {
        Some(source) if Path::new(file).extension().is_some_and(|ext| ext == "rs") => segments
            .iter()
            .enumerate()
            .filter(|(index, segment)| {
                *index <= source
                    || *index == last
                    || !LOCATIONS.split(' ').any(|name| name == **segment)
            })
            .map(|(_, segment)| *segment)
            .collect(),
        _ => segments,
    }
}

/// Generated, vendored, mock/mockup, fixture, documentation and build-support
/// content: inventoried, but never part of a production-first answer.
fn is_auxiliary_content(segments: &[&str], file: &str) -> bool {
    let has = |names: &[&str]| segments.iter().any(|segment| names.contains(segment));
    has(&[
        "generated",
        "vendor",
        "vendored",
        "mock",
        "mocks",
        "mockup",
        "mockups",
        "fixture",
        "fixtures",
        "__fixtures__",
        "fuzz",
        "fuzz_targets",
        "stories",
        "docs",
        "bench",
        "benches",
        "benchmark",
        "benchmarks",
        "script",
        "scripts",
        "temp",
        "dist",
        "build",
    ]) || segments.iter().any(|segment| {
        ["-bench", "_bench", "-benchmark", "_benchmark"]
            .iter()
            .any(|suffix| segment.ends_with(suffix))
    }) || matches!(file, "test.rs" | "tests.rs" | "spec.rs" | "specs.rs")
        || [
            ".md",
            ".markdown",
            ".mdown",
            ".mkd",
            ".mkdn",
            ".rst",
            ".adoc",
            ".asciidoc",
        ]
        .iter()
        .any(|extension| file.ends_with(extension))
        || file.contains(".min.")
        || file.contains(".openapi.")
        || file.contains(".gen.")
        || file.contains(".generated.")
}

fn is_tool_configuration(segments: &[&str], file: &str) -> bool {
    if segments.contains(&".vscode") {
        return true;
    }
    let path = Path::new(file);
    let extension = path.extension().and_then(|value| value.to_str());
    let stem = path.file_stem().and_then(|value| value.to_str());
    let is_json = extension.is_some_and(|value| value.eq_ignore_ascii_case("json"));
    let is_language_config = is_json
        && (matches!(file, "jsconfig.json" | "tsconfig.json")
            || ["jsconfig.", "tsconfig."]
                .iter()
                .any(|prefix| file.starts_with(prefix)));
    let is_script_config = extension.is_some_and(|value| {
        ["js", "cjs", "mjs", "ts", "cts", "mts"]
            .iter()
            .any(|candidate| value.eq_ignore_ascii_case(candidate))
    }) && stem.is_some_and(|value| value.ends_with(".config"));
    is_language_config || is_script_config
}

#[cfg(test)]
mod tests {
    use super::{PathClass, path_class};

    #[test]
    fn fixtures_test_data_and_result_data_are_not_product() {
        for path in [
            "tests/fixtures/dify/llm-simple.yml",
            "pkg/parser/testdata/input.go",
            "web/src/__fixtures__/user.ts",
            "benchmark-results/rust-real.json",
            "benchmark-results/accuracy-sweep-vs-js-0.3.14.txt",
            "perf/results/run-1.csv",
            "load_results/summary.json",
        ] {
            assert_ne!(path_class(path), PathClass::Product, "{path}");
        }
    }

    #[test]
    fn source_and_configuration_data_stay_product() {
        for path in [
            "src/operations/results/mod.rs",
            "src/results/catalog.json",
            "config/settings.json",
            "src/operations/build/mod.rs",
            "app/result_view.ts",
        ] {
            assert_eq!(path_class(path), PathClass::Product, "{path}");
        }
    }
}
