//! Readable labels and name lookups over a built model.

use super::{BuildModel, Member};
use crate::operations::build::ecosystem_details;

impl BuildModel {
    /// Path label for an answer. The stored id hex-encodes the repository root.
    pub(crate) fn member_label(&self, id: &str) -> String {
        self.workspaces
            .iter()
            .flat_map(|workspace| &workspace.members)
            .find(|member| member.id == id)
            .map_or_else(|| id.to_owned(), |member| member.manifest.clone())
    }

    pub(crate) fn target_label(&self, id: &str) -> String {
        for member in self
            .workspaces
            .iter()
            .flat_map(|workspace| &workspace.members)
        {
            if let Some(target) = member.targets.iter().find(|target| target.id == id) {
                let name = target
                    .name
                    .as_deref()
                    .or(target.path.as_deref())
                    .unwrap_or(target.kind);
                return if member.path.is_empty() {
                    format!("{}:{name}", target.kind)
                } else {
                    format!("{}:{name}@{}", target.kind, member.path)
                };
            }
        }
        id.to_owned()
    }

    pub(crate) fn module_label(&self, id: &str) -> String {
        for member in self
            .workspaces
            .iter()
            .flat_map(|workspace| &workspace.members)
        {
            if let Some(module) = member.modules.iter().find(|module| module.id == id) {
                return if module.path.is_empty() {
                    module.name.clone()
                } else {
                    format!("{}:{}", module.path, module.name)
                };
            }
        }
        id.to_owned()
    }

    pub(crate) fn task_label(&self, id: &str) -> String {
        for member in self
            .workspaces
            .iter()
            .flat_map(|workspace| &workspace.members)
        {
            if let Some(task) = member.tasks.iter().find(|task| task.id == id) {
                return if member.manifest.is_empty() {
                    task.name.clone()
                } else {
                    format!("{}@{}", task.name, member.manifest)
                };
            }
        }
        id.to_owned()
    }

    pub fn task_ids(&self, name: &str, member_ids: &[String]) -> Vec<String> {
        let mut ids = self
            .workspaces
            .iter()
            .flat_map(|workspace| &workspace.members)
            .filter(|member| member_ids.contains(&member.id))
            .flat_map(|member| &member.tasks)
            .filter(|task| task.name == name)
            .map(|task| task.id.clone())
            .collect::<Vec<_>>();
        ids.sort();
        ids.dedup();
        ids
    }

    pub fn target_ids(&self, kind: &str, name: Option<&str>, member_ids: &[String]) -> Vec<String> {
        let mut ids = self
            .workspaces
            .iter()
            .flat_map(|workspace| &workspace.members)
            .filter(|member| member_ids.contains(&member.id))
            .flat_map(|member| &member.targets)
            .filter(|target| {
                target.kind == kind && name.is_none_or(|name| target.name.as_deref() == Some(name))
            })
            .map(|target| target.id.clone())
            .collect::<Vec<_>>();
        ids.sort();
        ids.dedup();
        ids
    }

    pub fn target_exists(
        &self,
        kind: &str,
        name: &str,
        working: Option<&str>,
        package: Option<&str>,
        manifest: Option<&str>,
    ) -> bool {
        let working = working
            .unwrap_or_default()
            .trim_start_matches("./")
            .trim_end_matches('/');
        self.workspaces
            .iter()
            .flat_map(|workspace| &workspace.members)
            .filter(|member| selected(member, working, package, manifest))
            .flat_map(|member| &member.targets)
            .any(|target| target.kind == kind && target.name.as_deref() == Some(name))
    }

    pub fn target_sources(
        &self,
        kind: &str,
        name: &str,
        working: Option<&str>,
        package: Option<&str>,
        manifest: Option<&str>,
    ) -> Vec<String> {
        let working = working
            .unwrap_or_default()
            .trim_start_matches("./")
            .trim_end_matches('/');
        self.workspaces
            .iter()
            .flat_map(|workspace| &workspace.members)
            .filter(|member| selected(member, working, package, manifest))
            .flat_map(|member| {
                member
                    .targets
                    .iter()
                    .filter(move |target| {
                        target.kind == kind && target.name.as_deref() == Some(name)
                    })
                    .filter_map(|target| target.path.as_deref())
                    .map(|path| ecosystem_details::join(&member.path, path))
            })
            .collect()
    }
}

fn selected(member: &Member, working: &str, package: Option<&str>, manifest: Option<&str>) -> bool {
    if let Some(package) = package {
        return member.name.as_deref() == Some(package);
    }
    if let Some(manifest) = manifest {
        let manifest = manifest.trim_start_matches("./");
        return member.manifest == manifest
            || member.manifest == ecosystem_details::join(working, manifest);
    }
    working.is_empty() || member.path == working
}
