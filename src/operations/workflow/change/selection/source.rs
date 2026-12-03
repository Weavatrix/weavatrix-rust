//! Exact token positions for a call edge and simple formal parameters.

use crate::operations::syntax::matching_delimiter;
use std::ops::Range;
use weavatrix_graph::{SourcePosition, SourceSpan};
use weavatrix_parse::{Language, Token, TokenKind, tokenize_lite};

pub(super) struct Source {
    pub(super) tokens: Vec<Token>,
    text: String,
}

impl Source {
    pub(super) fn new(text: String, language: Language) -> Self {
        let tokens = tokenize_lite(&text, language);
        Self { tokens, text }
    }

    pub(super) fn at(&self, index: usize) -> &str {
        self.tokens
            .get(index)
            .map_or("", |token| token.text(&self.text))
    }

    fn offset(&self, position: SourcePosition) -> usize {
        self.tokens
            .partition_point(|token| (token.line, token.column) < (position.line, position.column))
    }

    pub(super) fn extent(&self, span: &SourceSpan) -> Range<usize> {
        self.offset(span.start)..self.offset(span.end)
    }

    pub(super) fn arguments_at(&self, span: &SourceSpan) -> Option<Vec<Range<usize>>> {
        let mut name = self.offset(span.start);
        let anchor = self.tokens.get(name)?;
        if (anchor.line, anchor.column) != (span.start.line, span.start.column) {
            return None;
        }
        while self.identifier(name) {
            match self.at(name + 1) {
                "(" => return self.arguments(name + 1),
                "." | "::" => name += 2,
                ":" if self.at(name + 2) == ":" => name += 3,
                _ => return None,
            }
        }
        None
    }

    pub(super) fn identifier(&self, index: usize) -> bool {
        self.tokens
            .get(index)
            .is_some_and(|token| token.kind == TokenKind::Identifier)
    }

    pub(super) fn literal(&self, index: usize) -> Option<&str> {
        let token = self.tokens.get(index)?;
        if token.kind != TokenKind::String {
            return None;
        }
        let raw = token.text(&self.text);
        let quote = raw
            .chars()
            .next()
            .filter(|ch| matches!(ch, '\'' | '"' | '`'))?;
        let value = raw.strip_prefix(quote)?.strip_suffix(quote)?;
        (!value.contains(['\\', '\n', '\r']) && !value.contains("${")).then_some(value)
    }

    pub(super) fn close(&self, opening: usize) -> Option<usize> {
        let start = self.at(opening);
        let end = match start {
            "(" => ")",
            "[" => "]",
            "{" => "}",
            _ => return None,
        };
        matching_delimiter(&self.tokens, &self.text, opening, (start, end))
    }

    pub(super) fn top_level(&self, range: Range<usize>) -> impl Iterator<Item = usize> + '_ {
        let mut cursor = range.start;
        std::iter::from_fn(move || {
            let index = cursor;
            if index >= range.end {
                return None;
            }
            cursor = self.close(index).map_or(index + 1, |end| end + 1);
            Some(index)
        })
    }

    pub(super) fn arrow(&self, index: usize) -> Option<usize> {
        match self.at(index) {
            "=>" => Some(index + 1),
            "=" if self.at(index + 1) == ">" => Some(index + 2),
            _ => None,
        }
    }

    pub(super) fn arguments(&self, open: usize) -> Option<Vec<Range<usize>>> {
        let close = self.close(open)?;
        let mut start = open + 1;
        let mut elements = Vec::new();
        for comma in self
            .top_level(start..close)
            .filter(|at| self.at(*at) == ",")
        {
            elements.push(start..comma);
            start = comma + 1;
        }
        if start < close {
            elements.push(start..close);
        }
        Some(elements)
    }

    pub(super) fn parameters(&self, extent: Range<usize>) -> Vec<Option<String>> {
        // The Rust adapter anchors a declaration at its name. Script
        // declarations may begin at the function keyword instead.
        let first = extent.start;
        let name = if self.identifier(first) && self.at(first + 1) == "(" {
            first
        } else if let Some(keyword) = extent
            .take_while(|index| self.at(*index) != "{")
            .find(|index| matches!(self.at(*index), "fn" | "function"))
        {
            keyword + 1
        } else {
            return Vec::new();
        };
        if !self.identifier(name) || self.at(name + 1) != "(" {
            return Vec::new();
        }
        self.arguments(name + 1)
            .unwrap_or_default()
            .into_iter()
            .filter(|part| {
                !part
                    .clone()
                    .take_while(|index| self.at(*index) != ":")
                    .any(|index| self.at(index) == "self")
            })
            .map(|part| {
                let at = part.start;
                (self.identifier(at) && (part.len() == 1 || self.at(at + 1) == ":"))
                    .then(|| self.at(at).to_owned())
            })
            .collect()
    }

    /// A bare parameter which has not been rebound before this use. A Rust
    /// `mut` parameter is excluded by `parameters`.
    pub(super) fn if_stable(&self, extent: Range<usize>, before: usize, name: &str) -> bool {
        let body = extent.take_while(|index| *index < before);
        for index in body {
            let word = self.at(index);
            if word == name
                && matches!(self.at(index + 1), "=" | "+=" | "-=" | "++" | "--")
                && !matches!(self.at(index + 2), "=" | ">")
            {
                return false;
            }
            if matches!(word, "let" | "const" | "var" | "for" | "catch") {
                let mut bound = (index + 1..before)
                    .take_while(|at| !matches!(self.at(*at), "=" | ";" | "{" | "}" | "in" | "of"));
                if bound.any(|at| self.at(at) == name) {
                    return false;
                }
            }
        }
        true
    }
}
