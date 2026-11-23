//! npm dependency declarations. No lockfile is read: a registry range is an
//! external declaration, and only a local spec that no workspace member
//! claims stays unresolved.

use super::model::{BuildCondition, BuildDependency, entity_id};

/// One `package.json` dependency entry: name, scope, and the declared spec.
pub(super) type NpmDeclaration = (String, &'static str, String);

pub(super) fn npm_dependencies(
    repository: &str,
    manifest: &str,
    dependencies: &[NpmDeclaration],
) -> Vec<BuildDependency> {
    dependencies
        .iter()
        .map(|(name, scope, spec)| BuildDependency {
            id: entity_id(
                repository,
                "build-dependency",
                &["npm", manifest, name, scope],
            ),
            name: name.clone(),
            native_name: name.clone(),
            member: None,
            source_target: None,
            target: None,
            scope,
            condition: "UNCONDITIONAL_DECLARATION".to_owned(),
            condition_ast: BuildCondition::Always,
            workspace_inherited: false,
            resolution: resolution(spec),
        })
        .collect()
}

/// A registry range, tag, alias, Git or URL spec names a package outside
/// the repository. `workspace:`, `file:`, `link:`, `portal:` and bare paths
/// name a local directory; a workspace link upgrades that to
/// `LOCAL_WORKSPACE_MEMBER` when the name is a member.
fn resolution(spec: &str) -> &'static str {
    let spec = spec.trim();
    let local = [
        "workspace:",
        "file:",
        "link:",
        "portal:",
        "./",
        "../",
        "/",
        "~/",
    ]
    .iter()
    .any(|prefix| spec.starts_with(prefix));
    if local {
        "LOCAL_PATH_UNRESOLVED"
    } else {
        "EXTERNAL_DECLARATION"
    }
}

#[cfg(test)]
mod tests {
    use super::resolution;

    #[test]
    fn registry_ranges_are_external_and_local_specs_are_not() {
        for spec in [
            "^4.19.0",
            "29.7.0",
            "latest",
            "npm:other@1",
            "github:a/b",
            "",
        ] {
            assert_eq!(resolution(spec), "EXTERNAL_DECLARATION", "{spec}");
        }
        for spec in ["workspace:*", "file:../shared", "link:./x", "../lib"] {
            assert_eq!(resolution(spec), "LOCAL_PATH_UNRESOLVED", "{spec}");
        }
    }
}
