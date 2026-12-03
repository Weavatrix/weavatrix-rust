//! Follow locally resolved wrapper calls from executable test case bodies.

use super::super::super::revisions::RevisionText;
use super::request::{Bindings, Eval, Request};
use super::script::{Call, Script};
use crate::engine::RepositoryState;
use crate::model::digest::sha256;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
use weavatrix_graph::AttributeValue;
use weavatrix_parse::Language;

const MAX_DEPTH: usize = 6;
const MAX_BYTES: usize = 256 * 1024;
const MAX_STEPS: usize = 24_000;

#[derive(Clone, Eq, PartialEq, Serialize)]
pub(super) struct Site {
    file: String,
    line: u32,
    column: u32,
    call: String,
}

pub(super) struct Client<'a> {
    state: &'a RepositoryState,
    reference: &'a str,
    revision: Option<RevisionText>,
    files: &'a BTreeSet<&'a str>,
    scripts: BTreeMap<String, Option<Rc<Script>>>,
    steps: usize,
}

impl<'a> Client<'a> {
    pub(super) fn new(
        state: &'a RepositoryState,
        reference: &'a str,
        files: &'a BTreeSet<&'a str>,
    ) -> Self {
        Self {
            state,
            reference,
            revision: (reference != "WORKTREE")
                .then(|| RevisionText::open(state, reference))
                .flatten(),
            files,
            scripts: BTreeMap::new(),
            steps: 0,
        }
    }

    pub(super) fn scan(&mut self, path: &str, found: &mut impl FnMut(Request, &[Site], &str)) {
        let Some(script) = self.load(path) else {
            return;
        };
        for body in script.test_bodies() {
            self.walk(
                path,
                &script,
                body,
                &Bindings::new(),
                &mut Vec::new(),
                found,
            );
            if self.capped() {
                break;
            }
        }
    }

    pub(super) fn capped(&self) -> bool {
        self.steps >= MAX_STEPS
    }

    fn load(&mut self, path: &str) -> Option<Rc<Script>> {
        self.scripts
            .entry(path.to_owned())
            .or_insert_with(|| {
                let language = script_language(path)?;
                let text = if self.reference == "WORKTREE" {
                    worktree_text(self.state, path)?
                } else {
                    self.revision.as_ref()?.text(path)?
                };
                (text.len() <= MAX_BYTES).then(|| Rc::new(Script::new(text, language)))
            })
            .clone()
    }

    fn walk(
        &mut self,
        path: &str,
        script: &Script,
        scope: Range<usize>,
        bindings: &Bindings,
        chain: &mut Vec<Site>,
        found: &mut impl FnMut(Request, &[Site], &str),
    ) {
        let eval = Eval {
            script,
            scope: scope.clone(),
            bindings,
        };
        for call in script.forwarding_calls(scope) {
            let fetch = call.name == "fetch" && call.member.is_none();
            if !fetch && !script.can_forward(&call) {
                continue;
            }
            if self.capped() {
                return;
            }
            self.steps += 1;
            if !eval.stable_call(&call) {
                continue;
            }
            let token = &script.source.tokens[call.at];
            let site = Site {
                file: path.to_owned(),
                line: token.line,
                column: token.column,
                call: call.member.map_or_else(
                    || call.name.to_owned(),
                    |member| format!("{}.{member}", call.name),
                ),
            };
            if chain.contains(&site) {
                continue;
            }
            chain.push(site);
            if fetch {
                if let Some(request) = eval.request(&call) {
                    found(request, chain, path);
                }
            } else if chain.len() < MAX_DEPTH {
                self.forward(path, &eval, &call, chain, found);
            }
            chain.pop();
        }
    }

    fn forward(
        &mut self,
        path: &str,
        eval: &Eval<'_>,
        call: &Call<'_>,
        chain: &mut Vec<Site>,
        found: &mut impl FnMut(Request, &[Site], &str),
    ) {
        let (target, module, function) =
            if let Some((import, exported, default)) = eval.script.import_target(call) {
                let Some(target) = resolve_path(self.files, path, import) else {
                    return;
                };
                let Some(module) = self.load(target) else {
                    return;
                };
                let Some(function) = module.export(exported, default) else {
                    return;
                };
                (target, module, function)
            } else if call.member.is_none() && eval.script.functions.contains_key(call.name) {
                let Some(module) = self.load(path) else {
                    return;
                };
                (path, module, call.name.to_owned())
            } else {
                return;
            };
        let Some(routine) = module.functions.get(&function) else {
            return;
        };
        let bindings = routine
            .parameters
            .iter()
            .enumerate()
            .filter_map(|(slot, name)| {
                let name = name.as_ref()?;
                let value = call
                    .args
                    .get(slot)
                    .and_then(|arg| eval.value(arg.clone(), call.at));
                Some((name.clone(), value))
            })
            .collect();
        self.walk(
            target,
            &module,
            routine.body.clone(),
            &bindings,
            chain,
            found,
        );
    }
}

fn worktree_text(state: &RepositoryState, path: &str) -> Option<String> {
    if let Some(text) = state.evidence().text(path) {
        return Some(text.to_owned());
    }
    let node = state.graph().node(&format!("file:{path}"))?;
    let AttributeValue::String(expected) = node.attributes.get("content_hash")? else {
        return None;
    };
    let file = state.root().join(path).canonicalize().ok()?;
    let root = state.root().canonicalize().ok()?;
    if !file.starts_with(root) {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(file)
        .ok()?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= MAX_BYTES && &sha256(&bytes) == expected)
        .then(|| String::from_utf8(bytes).ok())
        .flatten()
}

pub(super) fn script_language(path: &str) -> Option<Language> {
    let language = Language::from_extension(Path::new(path).extension()?.to_str()?)?;
    matches!(language, Language::JavaScript | Language::TypeScript).then_some(language)
}

pub(super) fn resolve_path<'a>(
    files: &BTreeSet<&'a str>,
    importer: &str,
    import: &str,
) -> Option<&'a str> {
    if !(import.starts_with("./") || import.starts_with("../"))
        || import.contains(['\\', ':', '%', '?', '#'])
    {
        return None;
    }
    let parent = importer.rsplit_once('/').map_or("", |(parent, _)| parent);
    let mut parts = parent
        .split('/')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    for part in import.split('/') {
        match part {
            "." => (),
            ".." => {
                parts.pop()?;
            }
            "" => return None,
            _ => parts.push(part),
        }
    }
    let direct = parts.join("/");
    if let Some(path) = files.get(direct.as_str()) {
        return Some(*path);
    }
    if Path::new(&direct).extension().is_some() {
        return None;
    }
    let mut matches = [".js", ".ts", ".mjs", "/index.js", "/index.ts"]
        .into_iter()
        .filter_map(|suffix| files.get(format!("{direct}{suffix}").as_str()).copied());
    let path = matches.next()?;
    matches.next().is_none().then_some(path)
}
