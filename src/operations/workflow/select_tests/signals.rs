//! Text and naming evidence: runner conventions, in-file tests, dispatch keys
//! a suite names, and parent-module mentions.

use super::dispatch::{Dispatch, FileSymbols};
use super::rank::Selected;
use crate::engine::RepositoryState;
use crate::operations::health::{is_test_suite, script_suite_stem};
use blazingly_json::json;
use std::path::Path;
use weavatrix_graph::{AttributeValue, NodeKind};

/// Most in-file test names one reason lists.
const NAMES_LISTED: usize = 20;

/// Every test suite in the graph with its source text, read once per call.
pub(super) struct Suites(Vec<Suite>);

struct Suite {
    path: String,
    text: String,
    lower: String,
}

impl Suites {
    pub(super) fn new(state: &RepositoryState) -> Self {
        let suites = state
            .graph()
            .nodes()
            .iter()
            .filter(|node| node.kind == NodeKind::File && is_test_suite(&node.label))
            .map(|node| {
                let text = super::source_text(state, &node.label).unwrap_or_default();
                Suite {
                    path: node.label.clone(),
                    lower: text.to_ascii_lowercase(),
                    text,
                }
            })
            .collect();
        Self(suites)
    }
}

/// `services/init.js` selects `init.test.js`, `init.spec.ts`, `test_init.py`
/// and `init_test.go`: the runner conventions in reverse.
pub(super) fn by_name(suites: &Suites, selected: &mut Selected, file: &str) {
    let Some(stem) = module_stem(file) else {
        return;
    };
    let family = language_family(file);
    for suite in &suites.0 {
        if language_family(&suite.path) == family
            && test_stem(&suite.path).is_some_and(|candidate| candidate == stem)
        {
            selected.record(
                &suite.path,
                json!({"kind": "name_convention", "via": file}),
                1,
            );
        }
    }
}

/// A changed source file that holds its own tests (`#[test]` functions in a
/// `#[cfg(test)]` module, or other test-only functions) selects itself.
pub(super) fn in_file_tests(
    state: &RepositoryState,
    symbols: &FileSymbols,
    selected: &mut Selected,
    file: &str,
) {
    let text = super::source_text(state, file).unwrap_or_default();
    let lines = text.lines().collect::<Vec<_>>();
    let rust = Path::new(file)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("rs"));
    let mut names = symbols
        .of(file)
        .iter()
        .filter_map(|index| state.graph().node_at(*index))
        .filter(|node| matches!(node.kind, NodeKind::Function | NodeKind::Method))
        .filter(|node| {
            matches!(
                node.attributes.get("test_only"),
                Some(AttributeValue::Bool(true))
            )
        })
        .filter(|node| {
            !rust
                || node
                    .span
                    .as_ref()
                    .is_some_and(|span| has_test_attribute(&lines, span.start.line))
        })
        .map(|node| node.label.clone())
        .collect::<Vec<_>>();
    if names.is_empty() {
        return;
    }
    names.sort();
    names.dedup();
    let total = names.len();
    names.truncate(NAMES_LISTED);
    selected.record(
        file,
        json!({"kind": "in_file_tests", "via": file, "tests": names, "tests_total": total}),
        0,
    );
}

/// A test attribute (`#[test]`, `#[tokio::test]`, `#[rstest]`) on one of the
/// few lines above the 1-based line a function starts on.
fn has_test_attribute(lines: &[&str], start: u32) -> bool {
    let start = usize::try_from(start).unwrap_or(usize::MAX);
    (1..=4)
        .filter_map(|back| start.checked_sub(back))
        .any(|line| {
            lines.get(line).is_some_and(|text| {
                let text = text.trim();
                text.starts_with("#[") && text.contains("test") && !text.contains("cfg(")
            })
        })
}

/// A suite that names a reaching dispatch key as a string literal calls the
/// handler that reaches the changed file.
pub(super) fn by_dispatch_key(
    suites: &Suites,
    selected: &mut Selected,
    file: &str,
    dispatch: &Dispatch,
) {
    for key in &dispatch.keys {
        let quoted = ['"', '\'', '`'].map(|quote| format!("{quote}{}{quote}", key.key));
        for suite in &suites.0 {
            if quoted
                .iter()
                .any(|needle| suite.text.contains(needle.as_str()))
            {
                selected.record(
                    &suite.path,
                    json!({
                        "kind": "dispatch_key",
                        "key": key.key,
                        "via": key.via,
                        "hub": key.hub,
                        "changed": file
                    }),
                    key.distance,
                );
            }
        }
    }
}

pub(super) fn by_module_mention(
    suites: &Suites,
    selected: &mut Selected,
    file: &str,
    allow_mention_only: bool,
) {
    let Some(module) = parent_module(file) else {
        return;
    };
    for suite in &suites.0 {
        if (allow_mention_only || selected.has_strong_reason(&suite.path, file))
            && mentions_module(&suite.lower, &module)
        {
            selected.record(
                &suite.path,
                json!({"kind": "module_mention", "via": file, "module": module}),
                2,
            );
        }
    }
}

fn parent_module(path: &str) -> Option<String> {
    const SKIP: &[&str] = &[
        "src", "test", "tests", "source", "crate", "lib", "main", "internal", "common", "core",
    ];
    let normalized = path.replace('\\', "/");
    let parent = Path::new(&normalized).parent()?.file_name()?.to_str()?;
    let module = parent.to_ascii_lowercase();
    (module.len() >= 5 && !SKIP.contains(&module.as_str())).then_some(module)
}

/// `lower` is the suite text already lowercased.
fn mentions_module(lower: &str, module: &str) -> bool {
    if lower.contains(&format!("/{module}/"))
        || lower.contains(&format!("/{module}."))
        || lower.contains(&format!("{module}::"))
    {
        return true;
    }
    lower
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .any(|token| token == module || token.split('_').any(|part| part == module))
}

/// The module name a test would carry: the file stem, lowercased.
fn module_stem(path: &str) -> Option<String> {
    let stem = Path::new(path.rsplit(['/', '\\']).next().unwrap_or(path))
        .file_stem()?
        .to_str()?
        .to_ascii_lowercase();
    (!stem.is_empty()).then_some(stem)
}

/// The module a test suite covers by its name, with the runner marker
/// stripped: `init.test` -> `init`, `test_init` -> `init`, `init_test` -> `init`.
fn test_stem(path: &str) -> Option<String> {
    let stem = module_stem(path)?;
    if language_family(path) == "script"
        && let Some(prefix) = script_suite_stem(&stem)
    {
        return Some(prefix.to_owned());
    }
    if language_family(path) == "swift" {
        return stem
            .strip_suffix("tests")
            .or_else(|| stem.strip_suffix("test"))
            .filter(|prefix| !prefix.is_empty())
            .map(str::to_owned);
    }
    if let Some(rest) = stem.strip_prefix("test_") {
        return (!rest.is_empty()).then(|| rest.to_owned());
    }
    if let Some(rest) = stem
        .strip_suffix("_test")
        .or_else(|| stem.strip_suffix("_tests"))
    {
        return (!rest.is_empty()).then(|| rest.to_owned());
    }
    path.replace('\\', "/")
        .to_ascii_lowercase()
        .split('/')
        .any(|part| part == "__tests__")
        .then_some(stem)
}

fn language_family(path: &str) -> String {
    let extension = Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match extension.as_str() {
        "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts" => "script".to_owned(),
        "py" | "pyi" => "python".to_owned(),
        "c" | "h" | "cc" | "cpp" | "cxx" | "hh" | "hpp" | "hxx" | "ixx" | "cppm" => {
            "native".to_owned()
        }
        _ => extension,
    }
}
