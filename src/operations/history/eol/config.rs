//! `core.autocrlf` as the `git` on `PATH` reads it, without running Git.
//!
//! Git's system config lives beside its installation, not at a fixed path:
//! Git for Windows under `%ProgramFiles%\Git`, a portable or Scoop install
//! under its own folder, a Unix build under `$prefix/etc` (`/etc` for the
//! `/usr` prefix). The installation is found from the first `git` on `PATH`,
//! following a Scoop shim to the executable it starts. Config `include`
//! directives are not followed.

use super::AutoCrlf;
use std::path::{Path, PathBuf};

/// `core.autocrlf` with Git's precedence: system, global, repository, worktree.
pub(super) fn autocrlf(git_dir: &Path, common_dir: &Path) -> AutoCrlf {
    let mut value = AutoCrlf::False;
    for file in config_files(git_dir, common_dir) {
        if let Ok(text) = std::fs::read_to_string(&file)
            && let Some(found) = config_autocrlf(&text)
        {
            value = found;
        }
    }
    value
}

fn config_files(git_dir: &Path, common_dir: &Path) -> Vec<PathBuf> {
    let mut files = system_configs();
    if let Some(global) = std::env::var_os("GIT_CONFIG_GLOBAL") {
        files.push(PathBuf::from(global));
    } else {
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from);
        let xdg = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|home| home.join(".config")));
        files.extend(xdg.map(|base| base.join("git").join("config")));
        files.extend(home.map(|home| home.join(".gitconfig")));
    }
    files.push(common_dir.join("config"));
    files.push(git_dir.join("config.worktree"));
    files
}

fn system_configs() -> Vec<PathBuf> {
    if std::env::var_os("GIT_CONFIG_NOSYSTEM").is_some_and(|value| truthy(&value)) {
        return Vec::new();
    }
    if let Some(path) = std::env::var_os("GIT_CONFIG_SYSTEM") {
        return vec![PathBuf::from(path)];
    }
    let installed = git_on_path().and_then(|git| installation_prefix(&git));
    if cfg!(windows) {
        // Git for Windows reads %ProgramData%\Git\config before its own.
        let mut files = std::env::var_os("ProgramData")
            .map(|data| PathBuf::from(data).join("Git").join("config"))
            .into_iter()
            .collect::<Vec<_>>();
        let root = installed.unwrap_or_else(|| {
            std::env::var_os("ProgramFiles")
                .map_or_else(|| PathBuf::from(r"C:\Program Files"), PathBuf::from)
                .join("Git")
        });
        files.push(root.join("etc").join("gitconfig"));
        files
    } else {
        vec![system_config_for_prefix(installed.as_deref())]
    }
}

fn truthy(value: &std::ffi::OsStr) -> bool {
    let value = value.to_string_lossy().to_ascii_lowercase();
    matches!(value.as_str(), "1" | "true" | "yes" | "on")
}

/// The first `git` executable on `PATH`.
fn git_on_path() -> Option<PathBuf> {
    let name = if cfg!(windows) { "git.exe" } else { "git" };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|directory| directory.join(name))
        .find(|candidate| candidate.is_file())
}

/// The installation prefix of a `git` executable: the folder that holds
/// `etc/gitconfig`. A Scoop shim names the executable it starts in a
/// `git.shim` file beside it.
fn installation_prefix(git: &Path) -> Option<PathBuf> {
    let shim = git.with_extension("shim");
    if let Ok(text) = std::fs::read_to_string(&shim)
        && let Some(target) = shim_target(&text)
    {
        return prefix_of(&target);
    }
    prefix_of(git)
}

/// `<prefix>/{bin,cmd}/git`, or Git for Windows' `<prefix>/mingw64/bin/git.exe`.
fn prefix_of(git: &Path) -> Option<PathBuf> {
    let directory = git.parent()?;
    let named = |path: &Path, names: &[&str]| {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| names.iter().any(|item| name.eq_ignore_ascii_case(item)))
    };
    if !named(directory, &["bin", "cmd"]) {
        return None;
    }
    let prefix = directory.parent()?;
    if named(prefix, &["mingw64", "mingw32", "clangarm64", "usr"])
        && let Some(root) = prefix.parent()
        && cfg!(windows)
    {
        return Some(root.to_path_buf());
    }
    Some(prefix.to_path_buf())
}

/// Git's own rule: the `/usr` prefix keeps its system config in `/etc`.
fn system_config_for_prefix(prefix: Option<&Path>) -> PathBuf {
    match prefix {
        Some(prefix) if prefix != Path::new("/usr") => prefix.join("etc").join("gitconfig"),
        _ => PathBuf::from("/etc/gitconfig"),
    }
}

/// The `path = "..."` line of a Scoop shim.
fn shim_target(text: &str) -> Option<PathBuf> {
    text.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == "path").then(|| PathBuf::from(value.trim().trim_matches('"')))
    })
}

/// The last `core.autocrlf` in one config file, if it sets one.
pub(super) fn config_autocrlf(text: &str) -> Option<AutoCrlf> {
    let mut in_core = false;
    let mut found = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') {
            let header = line.trim_start_matches('[').split(']').next().unwrap_or("");
            in_core = header.trim().eq_ignore_ascii_case("core");
            continue;
        }
        if !in_core || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let (key, value) = line.split_once('=').unwrap_or((line, "true"));
        if !key.trim().eq_ignore_ascii_case("autocrlf") {
            continue;
        }
        let value = value
            .split(['#', ';'])
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches('"')
            .to_ascii_lowercase();
        found = Some(match value.as_str() {
            "input" => AutoCrlf::Input,
            "true" | "yes" | "on" | "1" => AutoCrlf::True,
            _ => AutoCrlf::False,
        });
    }
    found
}

#[cfg(test)]
mod tests {
    use super::{AutoCrlf, config_autocrlf, prefix_of, shim_target, system_config_for_prefix};
    use std::path::{Path, PathBuf};

    #[test]
    fn autocrlf_reads_only_the_core_section() {
        assert_eq!(
            config_autocrlf("[core]\n\tautocrlf = true\n"),
            Some(AutoCrlf::True)
        );
        assert_eq!(
            config_autocrlf("[core]\nautocrlf=input\n"),
            Some(AutoCrlf::Input)
        );
        assert_eq!(config_autocrlf("[user]\nautocrlf = true\n"), None);
        assert_eq!(
            config_autocrlf("[core]\nautocrlf = true\n[core]\nAutoCRLF = false\n"),
            Some(AutoCrlf::False)
        );
    }

    #[test]
    fn a_scoop_shim_names_the_git_it_starts() {
        let shim = "path = \"C:\\Users\\me\\scoop\\apps\\git\\current\\bin\\git.exe\"\n";
        assert_eq!(
            shim_target(shim),
            Some(PathBuf::from(
                r"C:\Users\me\scoop\apps\git\current\bin\git.exe"
            ))
        );
        assert_eq!(shim_target("args = --x\n"), None);
    }

    #[test]
    fn the_prefix_is_the_folder_above_bin_or_cmd() {
        assert_eq!(
            prefix_of(Path::new("/scoop/apps/git/current/cmd/git.exe")),
            Some(PathBuf::from("/scoop/apps/git/current"))
        );
        assert_eq!(
            prefix_of(Path::new("/opt/homebrew/bin/git")),
            Some(PathBuf::from("/opt/homebrew"))
        );
        assert_eq!(prefix_of(Path::new("/tools/git")), None);
        if cfg!(windows) {
            assert_eq!(
                prefix_of(Path::new("/Git/mingw64/bin/git.exe")),
                Some(PathBuf::from("/Git"))
            );
        }
    }

    #[test]
    fn the_usr_prefix_keeps_its_system_config_in_etc() {
        assert_eq!(
            system_config_for_prefix(Some(Path::new("/usr"))),
            PathBuf::from("/etc/gitconfig")
        );
        assert_eq!(
            system_config_for_prefix(Some(Path::new("/opt/homebrew"))),
            Path::new("/opt/homebrew").join("etc").join("gitconfig")
        );
        assert_eq!(
            system_config_for_prefix(None),
            PathBuf::from("/etc/gitconfig")
        );
    }
}
