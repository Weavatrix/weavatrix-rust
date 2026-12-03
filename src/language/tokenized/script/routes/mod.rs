//! Bind method entries to names at their own property value. The parser
//! gives a route table its path and verb, but skips its value expressions.

use super::cursor::Cursor;
use super::reconcile::Lines;
use crate::language::{ReferenceFact, RouteHandlerFact};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use weavatrix_graph::EdgeKind;
use weavatrix_parse::{DeclarationKind, Facts, Reference, ReferenceKind, Span, TokenKind};

mod shorthand;

pub(in crate::language::tokenized) struct RouteSyntax<'source> {
    cursor: Cursor<'source>,
    lines: Lines<'source>,
    factories: BTreeSet<&'source str>,
    callbacks: Vec<(Range<usize>, &'source str, Span)>,
}

impl<'source> RouteSyntax<'source> {
    pub(super) fn new(cursor: Cursor<'source>, lines: Lines<'source>, facts: &Facts) -> Self {
        let constants = facts
            .declarations
            .iter()
            .filter(|decl| {
                decl.owner.is_none()
                    && matches!(
                        decl.kind,
                        DeclarationKind::Constant | DeclarationKind::Function
                    )
            })
            .filter_map(|decl| {
                let start = cursor
                    .tokens
                    .partition_point(|token| token.start < decl.span.start);
                let end = cursor
                    .tokens
                    .partition_point(|token| token.start < decl.span.end);
                let name = (start..end).find(|index| cursor.is(*index, &decl.name))?;
                (cursor.identifier(name)
                    && cursor.text_at(name) == decl.name
                    && cursor.punct(name + 1, "="))
                .then_some((name, decl.span))
            })
            .collect::<Vec<_>>();
        let factories = constants
            .iter()
            .filter(|(name, _)| forwards_first_argument(&cursor, name + 2))
            .map(|(name, _)| cursor.text_at(*name))
            .collect::<BTreeSet<_>>();
        let callbacks = constants
            .iter()
            .filter_map(|(name, span)| {
                let call = name + 2;
                if !factories.contains(cursor.text_at(call)) || !cursor.punct(call + 1, "(") {
                    return None;
                }
                let close = cursor.partner(call + 1)?;
                let value = first_value(&cursor, call + 2, close);
                let body = arrow_body(&cursor, value.start)?;
                (body < value.end).then(|| {
                    (
                        cursor.tokens[body].start..cursor.tokens[value.end - 1].end,
                        cursor.text_at(*name),
                        lines.span(span.start, cursor.tokens[close].end),
                    )
                })
            })
            .collect();
        Self {
            cursor,
            lines,
            factories,
            callbacks,
        }
    }

    pub(in crate::language::tokenized) fn callback_extent(&self, span: Span) -> Option<Span> {
        self.callbacks
            .iter()
            .find_map(|(_, _, extent)| (extent.start == span.start).then_some(*extent))
    }

    pub(in crate::language::tokenized) fn callback_owner(
        &self,
        reference: &Reference,
    ) -> Option<&str> {
        if reference.owner.is_some() || reference.kind != ReferenceKind::Call {
            return None;
        }
        self.callbacks
            .iter()
            .find_map(|(body, name, _)| body.contains(&reference.span.start).then_some(*name))
    }

    pub(in crate::language::tokenized) fn entry(
        &self,
        reference: &Reference,
        path: &str,
    ) -> Option<RouteHandlerFact> {
        let cursor = &self.cursor;
        let key = cursor
            .tokens
            .partition_point(|token| token.start < reference.span.start);
        let verb = cursor
            .tokens
            .partition_point(|token| token.start < reference.span.end)
            .checked_sub(1)?;
        if reference.kind != ReferenceKind::Call
            || cursor.kind(key) != Some(TokenKind::String)
            || !cursor.punct(key + 1, ":")
            || !cursor.punct(key + 2, "{")
            || !cursor.is(verb, &reference.name)
            || !cursor.punct(verb + 1, ":")
        {
            return None;
        }
        let close = cursor.partner(key + 2)?;
        if verb >= close {
            return None;
        }
        let value = first_value(cursor, verb + 2, close);
        Some(self.binding(value, reference.span, path))
    }

    fn binding(&self, value: Range<usize>, registration: Span, path: &str) -> RouteHandlerFact {
        let cursor = &self.cursor;
        let binding = self.wrapper_argument(&value).unwrap_or(value);
        let handler = self.name(&binding).map(|(receiver, token)| ReferenceFact {
            name: cursor.text_at(token).to_owned(),
            kind: EdgeKind::Calls,
            receiver: receiver.map(str::to_owned),
            qualified: receiver.is_some(),
            span: super::super::kinds::span(
                &self
                    .lines
                    .span(cursor.tokens[token].start, cursor.tokens[token].end),
                path,
            ),
            owner: None,
        });
        RouteHandlerFact {
            registration: super::super::kinds::span(&registration, path),
            handler,
        }
    }

    fn name(&self, value: &Range<usize>) -> Option<(Option<&str>, usize)> {
        let first = value.start;
        let cursor = &self.cursor;
        if !cursor.identifier(first) {
            return None;
        }
        match value.len() {
            1 => Some((None, first)),
            3 if cursor.punct(first + 1, ".") && cursor.identifier(first + 2) => {
                Some((Some(cursor.text_at(first)), first + 2))
            }
            _ => None,
        }
    }

    fn wrapper_argument(&self, value: &Range<usize>) -> Option<Range<usize>> {
        let cursor = &self.cursor;
        let first = value.start;
        if !self.factories.contains(cursor.text_at(first)) || !cursor.punct(first + 1, "(") {
            return None;
        }
        let close = cursor.partner(first + 1)?;
        (close + 1 == value.end).then(|| first_value(cursor, first + 2, close))
    }

    pub(in crate::language::tokenized) fn default_members(&self) -> BTreeMap<String, String> {
        let cursor = &self.cursor;
        let Some(open) = (0..cursor.len()).find_map(|at| {
            (cursor.is(at, "export") && cursor.is(at + 1, "default") && cursor.punct(at + 2, "{"))
                .then_some(at + 2)
        }) else {
            return BTreeMap::new();
        };
        let Some(close) = cursor.partner(open) else {
            return BTreeMap::new();
        };
        let mut members = BTreeMap::new();
        let mut at = open + 1;
        while at < close {
            let entry = first_value(cursor, at, close);
            if !cursor.identifier(at) {
                // A spread or computed key could override any named member.
                return BTreeMap::new();
            }
            let key = cursor.text_at(at).to_owned();
            let binding = match entry.len() {
                1 => Some(at),
                3 if cursor.punct(at + 1, ":") && cursor.identifier(at + 2) => Some(at + 2),
                _ => None,
            };
            if let Some(binding) = binding {
                members.insert(key, cursor.text_at(binding).to_owned());
            } else {
                members.remove(&key);
            }
            at = entry.end + 1;
        }
        members
    }
}

fn first_value(cursor: &Cursor<'_>, start: usize, end: usize) -> Range<usize> {
    let mut next = start;
    while next < end && !cursor.punct(next, ",") {
        next = if cursor.bracket(next) > 0 {
            cursor.partner(next).map_or(end, |close| close + 1)
        } else {
            next + 1
        };
    }
    start..next.min(end)
}

/// The arrow's body, following a bare or parenthesized parameter list.
fn arrow_body(cursor: &Cursor<'_>, mut start: usize) -> Option<usize> {
    if cursor.is(start, "async") {
        start += 1;
    }
    let arrow = if cursor.punct(start, "(") {
        cursor.partner(start)? + 1
    } else if cursor.identifier(start) {
        start + 1
    } else {
        return None;
    };
    cursor.arrow(arrow).then_some(arrow + 2)
}

/// Only follow a local factory whose returned arrow calls its first
/// parameter in a return expression. Do not assume every wrapper forwards.
fn forwards_first_argument(cursor: &Cursor<'_>, start: usize) -> bool {
    let parameter = start + usize::from(cursor.punct(start, "("));
    let name = cursor.text_at(parameter);
    if !cursor.identifier(parameter) {
        return false;
    }
    let Some(body) = arrow_body(cursor, start).and_then(|inner| arrow_body(cursor, inner)) else {
        return false;
    };
    let calls_parameter = |at| cursor.is(at, name) && cursor.punct(at + 1, "(");
    if !cursor.punct(body, "{") {
        return calls_parameter(body);
    }
    let returns_parameter = |open| {
        let mut at = open + 1;
        let Some(close) = cursor.partner(open) else {
            return false;
        };
        while at < close {
            if cursor.is(at, "return")
                && calls_parameter(at + 1 + usize::from(cursor.is(at + 1, "await")))
            {
                return true;
            }
            at = cursor
                .partner(at)
                .filter(|end| *end > at)
                .map_or(at + 1, |end| end + 1);
        }
        false
    };
    returns_parameter(body)
        || (cursor.is(body + 1, "try")
            && cursor.punct(body + 2, "{")
            && returns_parameter(body + 2))
}
