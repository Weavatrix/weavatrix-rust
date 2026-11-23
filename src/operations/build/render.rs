use super::ManifestIndex;
use super::cargo_manifest::{CargoManifest, cargo_default_target_path};
use super::model::{
    BuildCondition, BuildDependency, BuildModel, BuildTarget, BuildTask, TargetOptions, entity_id,
};
use crate::operations::optional_u64;
use blazingly_json::{Value, json};
use std::collections::BTreeMap;
const MAX_TARGETS: usize = 16;
const MAX_DEPENDENCIES: usize = 32;
const MAX_MODULES: usize = 24;
pub(super) fn report(args: &Value, model: &BuildModel) -> Result<Value, String> {
    let max_members = match optional_u64(args, "max_members")? {
        None => 500,
        Some(value @ 1..=2_000) => usize::try_from(value).unwrap_or(2_000),
        Some(_) => return Err("max_members must be between 1 and 2000".to_owned()),
    };
    let page = args.get("max_members").is_some();
    let target_limit = if page { 4 } else { MAX_TARGETS };
    let dependency_limit = if page { 8 } else { MAX_DEPENDENCIES };
    let module_limit = if page { 4 } else { MAX_MODULES };
    let workspaces_total = model.workspaces.len();
    let members_total = model
        .workspaces
        .iter()
        .map(|workspace| workspace.members.len())
        .sum::<usize>();
    let targets_truncated = model
        .workspaces
        .iter()
        .flat_map(|workspace| &workspace.members)
        .any(|member| member.targets.len() > target_limit);
    let tasks_truncated = model
        .workspaces
        .iter()
        .flat_map(|workspace| &workspace.members)
        .any(|member| member.tasks.len() > 50);
    let dependencies_truncated = model
        .workspaces
        .iter()
        .flat_map(|workspace| &workspace.members)
        .any(|member| {
            member
                .dependencies
                .len()
                .max(member.internal_dependencies.len())
                > dependency_limit
        });
    let runners_total = model.runners.len();
    let mut remaining = max_members;
    let rendered = model
        .workspaces
        .iter()
        .map(|workspace| {
            let take = remaining.min(workspace.members.len());
            remaining -= take;
            json!({
                "ecosystem": workspace.ecosystem,
                "id": workspace.id,
                "aggregator": workspace.aggregator,
                "default_members": workspace.default_members,
                "excluded_paths": workspace.excluded_paths,
                "members_total": workspace.members.len(),
                "members": workspace.members.iter().take(take).map(|item| super::ecosystem_details::page_member(item, page, (target_limit, dependency_limit, module_limit))).collect::<Vec<_>>()
            })
        })
        .collect::<Vec<_>>();
    Ok(json!({
        "schema_version": model.schema_version,
        "status": if !model.diagnostics.is_empty() || !model.input_capture.complete || members_total > max_members || targets_truncated || tasks_truncated || dependencies_truncated || runners_total > 200 {"INCOMPLETE"} else {"COMPLETE"},
        "workspaces": rendered,
        "workspaces_total": workspaces_total,
        "members_total": members_total,
        "max_members": max_members,
        "members_truncated": members_total > max_members,
        "targets_truncated": targets_truncated,
        "tasks_truncated": tasks_truncated,
        "dependencies_truncated": dependencies_truncated,
        "runners": model.runners.iter().take(200).collect::<Vec<_>>(),
        "runners_total": runners_total,
        "runners_truncated": runners_total > 200,
        "manifest_diagnostics": model.diagnostics,
        "input_capture": model.input_capture,
        "model": "manifest evidence only; no lockfile is read and no build tool was executed",
        "semantic_precision": "BOUNDED_STATIC"
    }))
}
pub(super) fn script_tasks(
    repository: &str,
    manifest: &str,
    scripts: &[(String, String)],
) -> Vec<BuildTask> {
    let ids = scripts
        .iter()
        .map(|(name, _)| {
            (
                name.clone(),
                entity_id(repository, "task", &["npm", manifest, name]),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let graph = scripts
        .iter()
        .map(|(name, command)| {
            (
                name.clone(),
                super::manifests::npm_script_invocations(command, &ids),
            )
        })
        .collect::<BTreeMap<_, _>>();
    scripts
        .iter()
        .map(|(name, command)| BuildTask {
            id: ids[name].clone(),
            kind: "script",
            name: name.clone(),
            command: command.clone(),
            invokes: graph[name]
                .iter()
                .filter_map(|target| ids.get(target).cloned())
                .collect(),
            cycle: super::manifests::npm_script_cycle(name, &graph),
            argument_forwarding: if command.contains(" -- ") {
                "EXPLICIT_DOUBLE_DASH"
            } else if graph[name].is_empty() {
                "NOT_APPLICABLE"
            } else {
                "SHELL_DEPENDENT"
            },
        })
        .collect()
}
pub(super) fn cargo_targets(
    repository: &str,
    parsed: &CargoManifest,
    index: &ManifestIndex,
    dir: &str,
    manifest: &str,
) -> Vec<BuildTarget> {
    let source = |suffix: &str| {
        if dir.is_empty() {
            suffix.to_owned()
        } else {
            format!("{dir}/{suffix}")
        }
    };
    let package_name = parsed.name.as_deref().unwrap_or_default();
    let mut targets = parsed
        .targets
        .iter()
        .map(|target| {
            build_target(
                (repository, manifest),
                target.kind,
                target.name.clone(),
                target.path.clone().or_else(|| {
                    cargo_default_target_path(
                        target.kind,
                        target.name.as_deref(),
                        package_name,
                        |candidate| index.contains_file(&source(candidate)),
                    )
                }),
                false,
                target.required_features.clone(),
                TargetOptions {
                    test: target.test,
                    bench: target.bench,
                    doctest: target.doctest,
                    harness: target.harness,
                    proc_macro: target.proc_macro,
                    composite: None,
                    extends: None,
                },
            )
        })
        .collect::<Vec<_>>();
    let mut add_implicit = |kind: &'static str, name: &str, path: &str| {
        if !index.contains_file(&source(path))
            || parsed.targets.iter().any(|target| {
                target.kind == kind
                    && (target.path.as_deref() == Some(path)
                        || (target.name.as_deref() == Some(name)
                            || (kind == "lib" && target.name.is_none())))
            })
        {
            return;
        }
        targets.push(build_target(
            (repository, manifest),
            kind,
            Some(name.to_owned()),
            Some(path.to_owned()),
            true,
            Vec::new(),
            TargetOptions::default(),
        ));
    };
    if parsed.autobins != Some(false) {
        add_implicit("bin", package_name, "src/main.rs");
    }
    if parsed.autolib != Some(false) {
        add_implicit("lib", &package_name.replace('-', "_"), "src/lib.rs");
    }
    // Cargo builds `build.rs` (or `package.build`) as the custom-build target
    // that build-dependencies attach to; `build = false` turns it off.
    match &parsed.build {
        Some(toml::Value::Boolean(false)) => {}
        Some(toml::Value::String(path)) => add_implicit("custom-build", "build-script-build", path),
        _ => add_implicit("custom-build", "build-script-build", "build.rs"),
    }
    for (kind, directory, enabled) in [
        ("test", "tests", parsed.autotests != Some(false)),
        ("bench", "benches", parsed.autobenches != Some(false)),
        ("example", "examples", parsed.autoexamples != Some(false)),
    ] {
        if !enabled {
            continue;
        }
        let prefix = source(&format!("{directory}/"));
        for path in index
            .labels()
            .iter()
            .filter_map(|file| file.strip_prefix(&prefix))
        {
            if let Some(name) = implicit_target_name(path) {
                add_implicit(kind, name, &format!("{directory}/{path}"));
            }
        }
    }
    targets
}

/// Build-dependencies compile into the custom-build target, so that target
/// is their source when the package has one.
pub(super) fn attach_build_script(targets: &[BuildTarget], dependencies: &mut [BuildDependency]) {
    let Some(script) = targets.iter().find(|target| target.kind == "custom-build") else {
        return;
    };
    for dependency in dependencies
        .iter_mut()
        .filter(|dependency| dependency.scope == "build-dependencies")
    {
        dependency.source_target = Some(script.id.clone());
    }
}

/// `name.rs` or `name/main.rs` directly under an auto-discovered directory.
fn implicit_target_name(path: &str) -> Option<&str> {
    path.strip_suffix(".rs")
        .filter(|name| !name.contains('/'))
        .or_else(|| {
            path.strip_suffix("/main.rs")
                .filter(|name| !name.contains('/'))
        })
}

fn build_target(
    context: (&str, &str),
    kind: &'static str,
    name: Option<String>,
    path: Option<String>,
    implicit: bool,
    required_features: Vec<String>,
    options: TargetOptions,
) -> BuildTarget {
    let (repository, manifest) = context;
    let logical = name.as_deref().or(path.as_deref()).unwrap_or(kind);
    let conditions: Vec<String> = required_features
        .iter()
        .map(|feature| format!("feature:{feature}"))
        .collect();
    let condition_ast = BuildCondition::atoms(&conditions, true);
    BuildTarget {
        id: entity_id(repository, "target", &["cargo", manifest, kind, logical]),
        kind,
        name,
        source_patterns: path.iter().cloned().collect(),
        path,
        implicit,
        applicability: if required_features.is_empty() {
            "DECLARED"
        } else {
            "CONDITIONAL_FEATURES"
        },
        required_features,
        conditions,
        condition_ast,
        options,
    }
}
