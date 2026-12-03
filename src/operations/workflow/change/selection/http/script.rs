//! Narrow JavaScript/TypeScript syntax for test cases and HTTP forwarding.

use super::super::source::Source;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use weavatrix_parse::Language;

pub(super) struct Script {
    pub(super) source: Source,
    pub(super) functions: BTreeMap<String, Function>,
    pub(super) constants: BTreeMap<String, usize>,
    imports: BTreeMap<String, (String, Option<String>)>,
    exports: BTreeSet<String>,
    default: BTreeMap<String, String>,
    bindings: BTreeSet<String>,
    servers: BTreeMap<String, String>,
}

pub(super) struct Function {
    pub(super) body: Range<usize>,
    pub(super) parameters: Vec<Option<String>>,
}

pub(super) struct Call<'a> {
    pub(super) name: &'a str,
    pub(super) member: Option<&'a str>,
    pub(super) at: usize,
    pub(super) args: Vec<Range<usize>>,
}

impl Script {
    pub(super) fn new(text: String, language: Language) -> Self {
        let mut script = Self {
            source: Source::new(text, language),
            functions: BTreeMap::new(),
            constants: BTreeMap::new(),
            imports: BTreeMap::new(),
            exports: BTreeSet::new(),
            default: BTreeMap::new(),
            bindings: BTreeSet::new(),
            servers: BTreeMap::new(),
        };
        let top = script
            .source
            .top_level(0..script.source.tokens.len())
            .collect::<Vec<_>>();
        for at in top {
            script.module_binding(at);
        }
        script.servers = super::origin::find(&script.source);
        script
    }

    fn module_binding(&mut self, at: usize) {
        let source = &self.source;
        let word = source.at(at);
        if matches!(word, "const" | "let" | "var" | "function" | "class")
            && source.identifier(at + 1)
        {
            self.bindings.insert(source.at(at + 1).to_owned());
        }
        if word == "import" {
            self.import(at);
        } else if word == "export" && source.at(at + 1) == "default" && source.at(at + 2) == "{" {
            for part in source.arguments(at + 2).unwrap_or_default() {
                let key = source.at(part.start);
                let local = match part.len() {
                    1 => key,
                    3 if source.at(part.start + 1) == ":" => source.at(part.start + 2),
                    _ => continue,
                };
                self.default.insert(key.to_owned(), local.to_owned());
            }
        } else if matches!(word, "const" | "function") && source.identifier(at + 1) {
            let name = source.at(at + 1).to_owned();
            let prefix = at - usize::from(source.at(at.saturating_sub(1)) == "async");
            if prefix > 0 && source.at(prefix - 1) == "export" {
                self.exports.insert(name.clone());
            }
            if let Some(function) = function(source, at) {
                self.functions.insert(name, function);
            } else if word == "const"
                && source.at(at + 2) == "="
                && source.literal(at + 3).is_some()
                && literal_ends(source, at + 3)
            {
                self.constants.insert(name, at + 3);
            }
        }
    }

    fn import(&mut self, at: usize) {
        let source = &self.source;
        let start = at + 1;
        if source.identifier(start) && source.at(start + 1) == "from" {
            if let Some(path) = source.literal(start + 2) {
                self.imports
                    .insert(source.at(start).to_owned(), (path.to_owned(), None));
            }
        } else if source.at(start) == "{"
            && let Some(end) = source.close(start)
            && source.at(end + 1) == "from"
            && let Some(path) = source.literal(end + 2)
        {
            for part in source.arguments(start).unwrap_or_default() {
                let exported = source.at(part.start);
                let local = match part.len() {
                    1 => exported,
                    3 if source.at(part.start + 1) == "as" => source.at(part.start + 2),
                    _ => continue,
                };
                self.imports.insert(
                    local.to_owned(),
                    (path.to_owned(), Some(exported.to_owned())),
                );
            }
        }
    }

    pub(super) fn import_target<'a>(&'a self, call: &Call<'a>) -> Option<(&'a str, &'a str, bool)> {
        let (path, exported) = self.imports.get(call.name)?;
        match (&call.member, exported.as_deref()) {
            (Some(name), None) => Some((path, name, true)),
            (None, Some(name)) => Some((path, name, false)),
            _ => None,
        }
    }

    pub(super) fn export(&self, name: &str, default: bool) -> Option<String> {
        if default {
            self.default.get(name).cloned()
        } else {
            self.exports.contains(name).then(|| name.to_owned())
        }
    }

    pub(super) fn binds(&self, name: &str) -> bool {
        self.bindings.contains(name) || self.imports.contains_key(name)
    }

    pub(super) fn can_forward(&self, call: &Call<'_>) -> bool {
        self.import_target(call).is_some()
            || (call.member.is_none() && self.functions.contains_key(call.name))
    }

    pub(super) fn local_server(&self, name: &str) -> Option<&str> {
        self.servers.get(name).map(String::as_str)
    }

    pub(super) fn test_bodies(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        self.calls(0..self.source.tokens.len()).filter_map(|call| {
            let runner = self.imports.get(call.name).map_or(
                matches!(call.name, "it" | "test"),
                |(path, name)| {
                    matches!(
                        path.as_str(),
                        "bun:test" | "vitest" | "@jest/globals" | "node:test"
                    ) && matches!(name.as_deref(), Some("it" | "test"))
                },
            );
            if !runner || !matches!(call.member, None | Some("only")) {
                return None;
            }
            let callback = call.args.get(1)?;
            let start = callback.start + usize::from(self.source.at(callback.start) == "async");
            let arrow = self.source.arrow(self.source.close(start)? + 1)?;
            body(&self.source, arrow).filter(|range| range.end <= callback.end)
        })
    }

    pub(super) fn calls(&self, range: Range<usize>) -> impl Iterator<Item = Call<'_>> {
        let end = range.end;
        range.filter_map(move |at| {
            let source = &self.source;
            if !source.identifier(at)
                || matches!(source.at(at.saturating_sub(1)), "." | "function" | "new")
            {
                return None;
            }
            let member =
                (source.at(at + 1) == "." && source.identifier(at + 2)).then(|| source.at(at + 2));
            let open = at + if member.is_some() { 3 } else { 1 };
            if source.at(open) != "(" || source.close(open)? >= end {
                return None;
            }
            Some(Call {
                name: source.at(at),
                member,
                at,
                args: source.arguments(open)?,
            })
        })
    }
    pub(super) fn forwarding_calls(&self, range: Range<usize>) -> impl Iterator<Item = Call<'_>> {
        let source = &self.source;
        let mut next = range.start;
        let mut nested = Vec::new();
        while next < range.end {
            let arrow = source.arrow(next).and_then(|at| body(source, at));
            let function = (source.at(next) == "function")
                .then(|| {
                    let open = next + 1 + usize::from(source.identifier(next + 1));
                    source.close(open).and_then(|end| body(source, end + 1))
                })
                .flatten();
            if let Some(inner) = arrow.or(function) {
                next = inner.end;
                nested.push(inner);
            } else {
                next += 1;
            }
        }
        self.calls(range)
            .filter(move |call| !nested.iter().any(|body| body.contains(&call.at)))
    }
}

fn function(source: &Source, at: usize) -> Option<Function> {
    let declaration = source.at(at) == "function";
    let open = if declaration {
        at + 2
    } else {
        if source.at(at + 2) != "=" {
            return None;
        }
        at + 3 + usize::from(source.at(at + 3) == "async")
    };
    if source.at(open) != "(" {
        return None;
    }
    let close = source.close(open)?;
    let start = if declaration {
        close + 1
    } else {
        source.arrow(close + 1)?
    };
    let body = body(source, start)?;
    let parameters = source
        .arguments(open)?
        .into_iter()
        .map(|part| {
            (source.identifier(part.start)
                && (part.len() == 1 || matches!(source.at(part.start + 1), "=" | ":")))
            .then(|| source.at(part.start).to_owned())
        })
        .collect();
    Some(Function { body, parameters })
}

fn body(source: &Source, start: usize) -> Option<Range<usize>> {
    if source.at(start) == "{" {
        return Some(start + 1..source.close(start)?);
    }
    let first = start + usize::from(source.at(start) == "await");
    let open = first + if source.at(first + 1) == "." { 3 } else { 1 };
    (source.at(open) == "(").then_some(())?;
    let end = source.close(open)? + 1;
    Some(start..end)
}

pub(super) fn literal_ends(source: &Source, at: usize) -> bool {
    matches!(source.at(at + 1), ";" | "")
        || source.tokens.get(at + 1).is_some_and(|next| {
            next.line > source.tokens[at].line
                && !matches!(source.at(at + 1), "+" | "." | "[" | "(" | "?" | "|" | "&")
        })
}
