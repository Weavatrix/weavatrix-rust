//! Direct values in `Bun.serve({ routes: ... })` are method-independent.

use super::{Cursor, RouteSyntax, first_value};
use crate::language::{DomainFact, FileFacts};
use std::collections::BTreeSet;
use std::ops::Range;
use weavatrix_graph::{EdgeKind, NodeKind};
use weavatrix_parse::TokenKind;

impl RouteSyntax<'_> {
    pub(in crate::language::tokenized) fn add_shorthand_routes(
        &self,
        path: &str,
        converted: &mut FileFacts,
    ) {
        let cursor = &self.cursor;
        let tables = (0..cursor.len())
            .filter_map(|at| routes_option(cursor, at))
            .filter_map(|value| table_open(cursor, value))
            .collect::<BTreeSet<_>>();
        for open in tables {
            let Some(close) = cursor.partner(open) else {
                continue;
            };
            for entry in properties(cursor, open, close) {
                let key = entry.start;
                let value = key + 2;
                if cursor.kind(key) != Some(TokenKind::String)
                    || !cursor.punct(key + 1, ":")
                    || value >= entry.end
                    || cursor.punct(value, "{")
                    || cursor.is(value, "false")
                {
                    continue;
                }
                let raw = cursor.text_at(key);
                let Some(route) = raw
                    .strip_prefix('\'')
                    .and_then(|body| body.strip_suffix('\''))
                    .or_else(|| {
                        raw.strip_prefix('"')
                            .and_then(|body| body.strip_suffix('"'))
                    })
                    .filter(|route| route.starts_with('/') && !route.contains('\\'))
                else {
                    continue;
                };
                let span = self
                    .lines
                    .span(cursor.tokens[key].start, cursor.tokens[key].end);
                let handler = self.binding(value..entry.end, span, path);
                converted.domains.push(DomainFact {
                    name: format!("ANY {route}"),
                    kind: NodeKind::Endpoint,
                    relation: EdgeKind::Exposes,
                    span: handler.registration.clone(),
                    owner: None,
                });
                converted.route_handlers.push(handler);
            }
        }
    }
}

fn properties<'cursor>(
    cursor: &'cursor Cursor<'_>,
    open: usize,
    close: usize,
) -> impl Iterator<Item = Range<usize>> + 'cursor {
    let mut at = open + 1;
    std::iter::from_fn(move || {
        if at >= close {
            return None;
        }
        let value = first_value(cursor, at, close);
        at = value.end + 1;
        Some(value)
    })
}

fn routes_option(cursor: &Cursor<'_>, at: usize) -> Option<Range<usize>> {
    if !cursor.is(at, "Bun")
        || !cursor.punct(at + 1, ".")
        || !cursor.is(at + 2, "serve")
        || !cursor.punct(at + 3, "(")
        || !cursor.punct(at + 4, "{")
        || at
            .checked_sub(1)
            .is_some_and(|prior| cursor.punct(prior, "."))
    {
        return None;
    }
    let open = at + 4;
    let close = cursor.partner(open)?;
    properties(cursor, open, close)
        .filter(|entry| {
            matches!(
                cursor.text_at(entry.start),
                "routes" | "'routes'" | "\"routes\""
            )
        })
        .last()
        .and_then(|entry| match entry.len() {
            1 => Some(entry),
            3.. if cursor.punct(entry.start + 1, ":") => Some(entry.start + 2..entry.end),
            _ => None,
        })
}

fn table_open(cursor: &Cursor<'_>, value: Range<usize>) -> Option<usize> {
    let first = value.start;
    if cursor.punct(first, "{") && cursor.partner(first)? + 1 == value.end {
        return Some(first);
    }
    let call = value.len() == 3 && cursor.punct(first + 1, "(") && cursor.punct(first + 2, ")");
    if !cursor.identifier(first) || !(value.len() == 1 || call) {
        return None;
    }
    let mut bindings = (0..first).filter(|at| {
        cursor.is(*at, "const")
            && cursor.is(at + 1, cursor.text_at(first))
            && cursor.punct(at + 2, "=")
    });
    let initializer = bindings.next()? + 3;
    if bindings.next().is_some() {
        return None;
    }
    if !call {
        return cursor.punct(initializer, "{").then_some(initializer);
    }
    let body = super::arrow_body(cursor, initializer)?;
    let open = body + 1;
    (cursor.punct(body, "(")
        && cursor.punct(open, "{")
        && cursor.partner(open)? + 1 == cursor.partner(body)?)
    .then_some(open)
}
