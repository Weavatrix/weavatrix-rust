//! Package edges between the repositories passed to `find_duplicates`.
//!
//! A link is recorded when another passed tree produces that package, or when
//! a Cargo path dependency canonicalizes into that tree.

use blazingly_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const MAX_LINKS: usize = 100;
const MAX_MANIFESTS: usize = 40;

pub(super) struct Repo {
    pub(super) name: String,
    pub(super) root: PathBuf,
}

pub(super) struct Decl {
    pub(super) ecosystem: &'static str,
    pub(super) package: String,
    pub(super) normalized: String,
    pub(super) path_hits: Option<usize>,
}

#[derive(Default)]
pub(super) struct Produced {
    cargo: BTreeSet<String>,
    npm: BTreeSet<String>,
    go: BTreeSet<String>,
    python: BTreeSet<String>,
}

impl Produced {
    fn has(&self, ecosystem: &str, name: &str) -> bool {
        match ecosystem {
            "cargo" => self.cargo.contains(name),
            "npm" => self.npm.contains(name),
            "go" => self.go.contains(name),
            "python" => self.python.contains(name),
            _ => false,
        }
    }

    pub(super) fn insert(&mut self, ecosystem: &str, name: String) {
        let set = match ecosystem {
            "cargo" => &mut self.cargo,
            "npm" => &mut self.npm,
            "go" => &mut self.go,
            "python" => &mut self.python,
            _ => return,
        };
        set.insert(name);
    }
}

pub(super) struct Scan {
    pub(super) produced: Produced,
    pub(super) decls: Vec<Decl>,
}

pub(super) fn links(repos: &[Repo]) -> Vec<Value> {
    let scans = repos
        .iter()
        .map(|repo| scan(repo, repos))
        .collect::<Vec<_>>();
    let mut links = Vec::new();
    let mut seen = BTreeSet::<(String, String, &str, String)>::new();
    for (index, scan) in scans.iter().enumerate() {
        for decl in &scan.decls {
            if links.len() == MAX_LINKS {
                return links;
            }
            let Some(target) = resolve(index, decl, &scans) else {
                continue;
            };
            let stamp = (
                repos[index].name.clone(),
                repos[target].name.clone(),
                decl.ecosystem,
                decl.package.clone(),
            );
            if seen.insert(stamp) {
                links.push(link(
                    &repos[index].name,
                    &repos[target].name,
                    decl.ecosystem,
                    &decl.package,
                ));
            }
        }
    }
    links
}

fn resolve(from: usize, decl: &Decl, scans: &[Scan]) -> Option<usize> {
    decl.path_hits.filter(|target| *target != from).or_else(|| {
        scans.iter().enumerate().find_map(|(index, scan)| {
            (index != from && scan.produced.has(decl.ecosystem, &decl.normalized)).then_some(index)
        })
    })
}

fn link(from: &str, to: &str, ecosystem: &str, package: &str) -> Value {
    let mut value = json!({"from": from});
    if let Some(object) = value.as_object_mut() {
        object.insert("to".to_owned(), json!(to));
        object.insert("ecosystem".to_owned(), json!(ecosystem));
        object.insert("package".to_owned(), json!(package));
    }
    value
}

fn scan(repo: &Repo, repos: &[Repo]) -> Scan {
    let mut scan = Scan {
        produced: Produced::default(),
        decls: Vec::new(),
    };
    for path in manifests(&repo.root) {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        match path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "cargo.toml" => read_cargo(&text, &path, repos, &mut scan),
            "package.json" => super::families::read_npm(&text, &mut scan),
            "go.mod" => super::families::read_go(&text, &mut scan),
            "pyproject.toml" => super::families::read_python(&text, &mut scan),
            _ => {}
        }
    }
    scan
}

fn manifests(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    collect_manifests(root, "", 0, &mut found);
    found
}

fn collect_manifests(directory: &Path, relative: &str, depth: usize, found: &mut Vec<PathBuf>) {
    if found.len() >= MAX_MANIFESTS {
        return;
    }
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        if found.len() >= MAX_MANIFESTS {
            return;
        }
        let name = entry.file_name();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_symlink() {
            continue;
        }
        let path = entry.path();
        if kind.is_dir() {
            let child = format!("{relative}/{}", name.to_string_lossy());
            let child = child.trim_start_matches('/');
            // The graph scanner's directory policy, plus the engine's own output.
            let skipped = child == ".weavatrix"
                || crate::analyzer::scan_policy::excluded_directory(child).is_some();
            if !skipped && depth < 2 {
                collect_manifests(&path, child, depth + 1, found);
            }
            continue;
        }
        if matches!(
            name.to_string_lossy().to_ascii_lowercase().as_str(),
            "cargo.toml" | "go.mod" | "package.json" | "pyproject.toml"
        ) {
            found.push(path);
        }
    }
}

fn read_cargo(text: &str, manifest: &Path, repos: &[Repo], scan: &mut Scan) {
    let mut section = "";
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        if let Some(header) = bracket(line) {
            section = if header == "package" {
                "package"
            } else if dep_header(&header) {
                "deps"
            } else {
                ""
            };
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = unquote(key.trim());
        if section == "package" && key == "name" {
            scan.produced.insert("cargo", dash_norm(value));
        } else if section == "deps" && !key.is_empty() {
            scan.decls.push(Decl {
                ecosystem: "cargo",
                package: key.clone(),
                normalized: dash_norm(&key),
                path_hits: cargo_path(value)
                    .and_then(|relative| landing(manifest, &relative, repos)),
            });
        }
    }
}

fn dep_header(header: &str) -> bool {
    matches!(
        header,
        "dependencies" | "dev-dependencies" | "build-dependencies"
    ) || header.ends_with(".dependencies")
}

fn cargo_path(value: &str) -> Option<String> {
    let after = value
        .split("path")
        .nth(1)?
        .trim_start()
        .trim_start_matches('=')
        .trim_start();
    let quote = after.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let rest = after.get(quote.len_utf8()..)?;
    Some(rest[..rest.find(quote)?].to_owned())
}

fn landing(manifest: &Path, relative: &str, repos: &[Repo]) -> Option<usize> {
    let target = std::fs::canonicalize(manifest.parent()?.join(relative)).ok()?;
    repos
        .iter()
        .position(|repo| target == repo.root || target.starts_with(&repo.root))
}

pub(super) fn bracket(line: &str) -> Option<String> {
    (line.starts_with('[') && line.ends_with(']') && !line[1..].contains('['))
        .then(|| line.trim_matches(['[', ']']).trim().to_owned())
}

pub(super) fn keyed(line: &str, key: &str) -> Option<String> {
    let (found, value) = line.split_once('=')?;
    (found.trim() == key).then(|| unquote(value.trim()))
}

pub(super) fn dash_norm(value: &str) -> String {
    unquote(value).to_ascii_lowercase().replace('-', "_")
}

pub(super) fn unquote(value: &str) -> String {
    value.trim().trim_matches(['"', '\'']).to_owned()
}
