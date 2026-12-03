//! Recognise a harness URL taken from an imported server started on loopback.

use super::super::source::Source;
use super::script::literal_ends;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn find(source: &Source) -> BTreeMap<String, String> {
    let mut origins = BTreeMap::new();
    let mut rejected = BTreeSet::new();
    for at in 0..source.tokens.len() {
        if !source.identifier(at) || source.at(at + 1) != "=" || source.at(at + 2) == "=" {
            continue;
        }
        let name = source.at(at);
        if source.literal(at + 2) == Some("") && literal_ends(source, at + 2) {
            continue;
        }
        let Some(server) = server_url(source, at + 2) else {
            rejected.insert(name);
            continue;
        };
        let Some(origin) = startup(source, at, server) else {
            rejected.insert(name);
            continue;
        };
        if let Some(prior) = origins.insert(name.to_owned(), origin.to_owned())
            && prior != origin
        {
            rejected.insert(name);
        }
    }
    origins.retain(|name, _| !rejected.contains(name.as_str()));
    origins
}

fn server_url(source: &Source, at: usize) -> Option<&str> {
    let server = source.at(at + 2);
    let exact = [(0, "String"), (1, "("), (3, "."), (4, "url"), (5, ")")];
    if !source.identifier(at + 2)
        || !exact
            .iter()
            .all(|(offset, word)| source.at(at + offset) == *word)
    {
        return None;
    }
    let suffix = [
        (6, "."),
        (7, "replace"),
        (8, "("),
        (9, r"/\/$/"),
        (10, ","),
        (12, ")"),
    ];
    (suffix
        .iter()
        .all(|(offset, word)| source.at(at + offset) == *word)
        && source.literal(at + 11) == Some("")
        && literal_ends(source, at + 12))
    .then_some(server)
}

fn startup<'a>(source: &'a Source, before: usize, server: &str) -> Option<&'a str> {
    let at = (0..before)
        .rev()
        .find(|&at| source.at(at) == server && source.at(at + 1) == "=")?;
    let factory = source.at(at + 2);
    if !source.identifier(at + 2) || source.at(at + 3) != "(" {
        return None;
    }
    let options = source.arguments(at + 3)?;
    let arg = options.first()?;
    if source.at(arg.start) != "{" || source.close(arg.start)? + 1 != arg.end {
        return None;
    }
    let fields = source.arguments(arg.start)?;
    if fields
        .iter()
        .any(|part| !source.identifier(part.start) || source.at(part.start + 1) != ":")
    {
        return None;
    }
    let mut host = fields
        .iter()
        .filter(|part| source.at(part.start) == "hostname");
    let field = host.next()?;
    if host.next().is_some()
        || field.len() != 3
        || !matches!(
            source.literal(field.start + 2),
            Some("127.0.0.1" | "localhost")
        )
    {
        return None;
    }
    let binding = (0..at).rev().find(|&cursor| {
        let import = [
            (0, "const"),
            (1, "{"),
            (2, factory),
            (3, "}"),
            (4, "="),
            (5, "await"),
            (6, "import"),
            (7, "("),
            (9, ")"),
        ];
        import
            .iter()
            .all(|(offset, word)| source.at(cursor + offset) == *word)
    })?;
    source.literal(binding + 8)
}
