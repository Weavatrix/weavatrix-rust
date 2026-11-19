//! Child paths stay inside the launch root. `open_repo` still needs a retarget flag.

use super::ParallelEngine;
use super::support::{lock, text};
use crate::engine::{Weavatrix, display_root};
use crate::operations;
use blazingly_json::{Value, json};
use std::path::{Path, PathBuf};

impl ParallelEngine {
    pub(super) fn open_repo(
        &self,
        args: &Value,
        repo: &mut String,
        reused: &mut bool,
    ) -> Result<Value, String> {
        let path = args
            .get("path")
            .and_then(Value::as_str)
            .ok_or("path must be a string")?;
        *repo = path.to_owned();
        let pin = self.pin_root();
        if !self.allow_retarget && !same_place(&pin, Path::new(path)) {
            return Err(format!(
                "active repository is pinned to {}; refusing open_repo to {path}; \
                 relaunch with --allow-retarget only for intentional multi-root sessions",
                display_root(&pin)
            ));
        }
        let state = self.lane_state(&pin, reused)?;
        let mut local = Weavatrix::from_state(state);
        let mut owned = args.clone();
        if let Some(object) = owned.as_object_mut() {
            object.remove("repository");
            object.insert(
                "expected_repository".to_owned(),
                json!(pin.display().to_string()),
            );
        }
        let report = operations::call(&mut local, "open_repo", owned)?;
        let opened = local.state().clone();
        if report.get("built").and_then(Value::as_bool).unwrap_or(true) {
            *reused = false;
        }
        if self.allow_retarget {
            *lock(&self.pin) = opened.root().to_path_buf();
        }
        self.write_back(opened);
        Ok(report)
    }

    pub(super) fn resolve(&self, args: &Value) -> Result<PathBuf, String> {
        let Some(requested) = text(args, "repository") else {
            return Ok(self.pin_root());
        };
        let raw = Path::new(requested);
        let joined = if raw.is_absolute() {
            raw.to_path_buf()
        } else {
            self.launch.join(raw)
        };
        let canonical = joined.canonicalize().map_err(|_| {
            format!(
                "repository {requested} is not a directory inside {}",
                display_root(&self.launch)
            )
        })?;
        if !canonical.is_dir() {
            return Err(format!("repository {requested} is not a directory"));
        }
        if canonical != self.launch && !canonical.starts_with(&self.launch) {
            return Err(format!(
                "repository {requested} is outside the launch root {}",
                display_root(&self.launch)
            ));
        }
        Ok(canonical)
    }
}

pub(super) fn accept_expected(
    engine: &ParallelEngine,
    args: &Value,
    target: &Path,
) -> Result<(), String> {
    let Some(expected) = text(args, "expected_repository") else {
        return Ok(());
    };
    if same_place(Path::new(expected), &engine.launch)
        || same_place(Path::new(expected), target)
        || same_place(Path::new(expected), &engine.pin_root())
    {
        return Ok(());
    }
    Err(format!(
        "active repository is {}, not the expected {expected}. This process answers about its \
         launch root. Relaunch it on the expected repository. open_repo changes that root only \
         when the process was started with --allow-retarget",
        display_root(&engine.launch)
    ))
}

/// A bare folder name on either side names the other side's last folder.
/// It is compared first: canonicalizing a bare name resolves it against the
/// process directory, which is not the repository it names.
fn same_place(left: &Path, right: &Path) -> bool {
    let label = |path: &Path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .map(str::to_ascii_lowercase)
    };
    let bare = |path: &Path| {
        let mut parts = path.components();
        matches!(parts.next(), Some(std::path::Component::Normal(_))) && parts.next().is_none()
    };
    if (bare(left) || bare(right)) && label(left).is_some() && label(left) == label(right) {
        return true;
    }
    if let (Ok(left), Ok(right)) = (left.canonicalize(), right.canonicalize()) {
        return left == right;
    }
    norm(left) == norm(right)
}

fn norm(path: &Path) -> String {
    let raw = path.to_string_lossy();
    #[cfg(windows)]
    {
        raw.trim_end_matches(['/', '\\'])
            .replace('/', "\\")
            .to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        raw.trim_end_matches('/').to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::same_place;
    use std::path::Path;

    #[test]
    fn a_bare_folder_name_names_the_root_on_either_side() {
        let root = std::env::temp_dir()
            .join("wvx-missing-parent")
            .join("weavatrix-rust");
        assert!(same_place(Path::new("weavatrix-rust"), &root));
        assert!(same_place(&root, Path::new("Weavatrix-Rust")));
        assert!(!same_place(Path::new("weavatrix"), &root));
        assert!(!same_place(Path::new("other/weavatrix-rust"), &root));
    }
}
