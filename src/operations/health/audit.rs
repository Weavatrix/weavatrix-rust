use super::{coverage, cycles, debt, dependencies, runtime, test_evidence};
use crate::engine::RepositoryState;
use crate::operations::{optional_bool, optional_str, optional_u64};
use blazingly_json::{Value, json};
use std::collections::BTreeMap;

pub(in crate::operations) fn audit(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    let max = usize::try_from(optional_u64(args, "max_findings")?.unwrap_or(30))
        .map_err(|_| "max_findings is too large".to_owned())?;
    let (category, min_severity) = validate_options(args)?;
    let all_cycles =
        if category_matches(category, "structure") && severity_at_least("medium", min_severity) {
            cycles::runtime_dependency_cycles(state.graph(), args)
        } else {
            Vec::new()
        };
    let cycles_total = all_cycles.len();
    let cycles = all_cycles.into_iter().take(max).collect::<Vec<_>>();
    let mut language_counts = BTreeMap::<String, u64>::new();
    for node in state.graph().nodes() {
        if let Some(language) = &node.language {
            *language_counts.entry(language.clone()).or_default() += 1;
        }
    }
    let focused = category.is_some_and(|value| value != "all");
    let dependency_report = if category_matches(category, "dependencies") {
        dependencies::report(state, max, (true, min_severity))
    } else {
        skipped_section()
    };
    let runtime_report = if category_matches(category, "runtime") {
        runtime::runtime(state, max, true, min_severity)
    } else {
        skipped_section()
    };
    let coverage_report = if focused {
        skipped_section()
    } else {
        coverage::coverage(state, &json!({}))?
    };
    let tests_enabled = optional_bool(args, "include_tests")?.unwrap_or(true)
        && category_matches(category, "tests");
    let test_report = test_evidence::report(state, args, tests_enabled, max)?;
    let diagnostics = if category_matches(category, "diagnostics") {
        state.snapshot().diagnostics.as_slice()
    } else {
        &[]
    };
    let findings = diagnostics.iter().take(max).collect::<Vec<_>>();
    let (resolution, thin) = edge_resolution(state);
    // The verdict reads the full sets: max_findings bounds the rows shown,
    // never what the audit found.
    let reviewing = [&runtime_report, &dependency_report]
        .iter()
        .any(|report| report["status"] == "REVIEW")
        || cycles_total > 0
        || !diagnostics.is_empty()
        || test_report["status"] == "FAIL"
        || thin;
    let debt = debt::debt(state, args, max, &runtime_report)?;
    let mut report = json!({
        "status": if reviewing {"REVIEW"} else {"PASS"},
        "execution": {"status": "COMPLETE"},
        "resolution": resolution,
        "findings": findings,
        "findings_total": diagnostics.len(),
        "cycles": cycles,
        "cycles_total": cycles_total,
        "languages": language_counts,
        "dependency_report": dependency_report,
        "runtime_report": runtime_report,
        "coverage_report": coverage_report,
        "test_report": test_report,
        "debt": debt,
        "scope": scope(state)
    });
    // The matrix is a static property of the build. Callers that need it opt in.
    if optional_bool(args, "include_capabilities")?.unwrap_or(false)
        && let Some(object) = report.as_object_mut()
    {
        object.insert(
            "capability_matrix".to_owned(),
            json!(state.snapshot().capabilities),
        );
    }
    Ok(report)
}

fn validate_options(args: &Value) -> Result<(Option<&str>, u8), String> {
    let _ = optional_bool(args, "include_tests")?;
    let _ = optional_bool(args, "include_classified")?;
    let category = optional_str(args, "category")?;
    if category.is_some_and(|value| {
        !matches!(
            value,
            "all" | "diagnostics" | "structure" | "dependencies" | "runtime" | "tests"
        )
    }) {
        return Err(
            "category must be all, diagnostics, structure, dependencies, runtime, or tests"
                .to_owned(),
        );
    }
    let min_severity = match optional_str(args, "min_severity")?.unwrap_or("low") {
        "low" => 0,
        "medium" => 1,
        "high" => 2,
        "critical" => 3,
        _ => return Err("min_severity must be low, medium, high, or critical".to_owned()),
    };
    if let Some(view) = optional_str(args, "debt")?
        && !matches!(view, "new" | "existing" | "all")
    {
        return Err("debt must be new, existing, or all".to_owned());
    }
    if let Some(changed) = args.get("changed_files") {
        let changed = changed
            .as_array()
            .ok_or_else(|| "changed_files must be an array of strings".to_owned())?;
        if changed.iter().any(|path| path.as_str().is_none()) {
            return Err("changed_files must contain only strings".to_owned());
        }
    }
    Ok((category, min_severity))
}

/// Which analyzed files the dependency and runtime rules did not read.
///
/// Those rules evaluate production files only. Besides tests, CI, docs,
/// scripts, generated, vendored and build-output paths are classified out by
/// name; the directories holding the most of those are listed so the
/// exclusion is never silent.
fn scope(state: &RepositoryState) -> Value {
    const LISTED: usize = 10;
    let (mut product, mut tests, mut classified) = (0_u64, 0_u64, 0_u64);
    let mut directories = BTreeMap::<String, u64>::new();
    for node in state.graph().nodes() {
        if node.kind != weavatrix_graph::NodeKind::File {
            continue;
        }
        match super::paths::path_class(&node.label) {
            super::paths::PathClass::Product => product += 1,
            super::paths::PathClass::Test => tests += 1,
            super::paths::PathClass::Classified => {
                classified += 1;
                let directory = node
                    .label
                    .rsplit_once('/')
                    .map_or("(root)", |(directory, _)| directory);
                *directories.entry(directory.to_owned()).or_default() += 1;
            }
        }
    }
    let mut ranked = directories.into_iter().collect::<Vec<_>>();
    ranked.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
    let listed = ranked
        .iter()
        .take(LISTED)
        .map(|(path, files)| json!({"path": path, "files": files}))
        .collect::<Vec<_>>();
    let mut scope = json!({
        "basis": "dependency and runtime rules read production files only",
        "production_files": product,
        "test_files": tests,
        "classified_files": classified,
        "classified_directories": listed,
        "classified_directories_truncated": ranked.len() > LISTED
    });
    if let Some(exclusions) = crate::operations::graph::views::listed_scan_exclusions(state)
        && let Some(object) = scope.as_object_mut()
    {
        object.insert("scan_exclusions".to_owned(), exclusions);
    }
    scope
}

fn category_matches(selected: Option<&str>, candidate: &str) -> bool {
    selected.is_none_or(|value| value == "all" || value == candidate)
}

fn skipped_section() -> Value {
    json!({
        "status": "SKIPPED",
        "collected": false,
        "findings_total": 0,
        "findings": [],
        "execution": {"status": "COMPLETE"},
        "reason": "this section was not requested"
    })
}

fn edge_resolution(state: &RepositoryState) -> (Value, bool) {
    let evidence = &state.census().evidence;
    let parsed = evidence.get("parsed").copied().unwrap_or(0);
    let resolved = evidence.get("resolved").copied().unwrap_or(0);
    let thin = parsed >= 200 && resolved.saturating_mul(5) < parsed;
    (
        json!({
            "parsed_edges": parsed,
            "resolved_edges": resolved,
            "thin": thin
        }),
        thin,
    )
}

pub(super) fn severity_at_least(severity: &str, minimum: u8) -> bool {
    let rank = match severity {
        "low" => 0,
        "medium" => 1,
        "high" => 2,
        "critical" => 3,
        _ => return false,
    };
    rank >= minimum
}
