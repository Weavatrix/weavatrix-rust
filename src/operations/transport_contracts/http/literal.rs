//! Client URL shapes for HTTP contract matching. A URL is static text plus
//! dynamic parts (`${...}`, `#{...}`, and non-literal `+` operands). A leading
//! dynamic part followed by `/` is a base URL; an inner one is exactly one
//! path segment. `http_route::match_route` compares the path segment by
//! segment.

use super::{Token, TokenKind, argument_segments};

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Text(String),
    Dynamic,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Segment {
    Static(String),
    Dynamic,
}

/// The path a client call names, with any origin removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ClientUrl {
    pub(super) base_prefix: bool,
    pub(super) segments: Vec<Segment>,
    pub(super) trailing_slash: bool,
}

/// Every URL candidate one call's arguments hold, each with the lines its
/// string literals start on.
pub(super) fn call_urls(args: &[Token], source: &str) -> Vec<(ClientUrl, Vec<u32>)> {
    let mut urls = Vec::new();
    for segment in argument_segments(args, source) {
        if let Some(parts) = concatenation(segment, source) {
            let lines = segment
                .iter()
                .filter(|token| token.kind == TokenKind::String)
                .map(|token| token.line)
                .collect();
            if let Some(url) = client_url(parts) {
                urls.push((url, lines));
            }
            continue;
        }
        for token in segment
            .iter()
            .filter(|token| token.kind == TokenKind::String)
        {
            if let Some(url) = string_parts(token.text(source)).and_then(client_url) {
                urls.push((url, vec![token.line]));
            }
        }
    }
    urls
}

/// The parts of a `+` concatenation of literals and expressions, or `None`
/// when the argument is any other expression or holds no literal at all.
fn concatenation(segment: &[Token], source: &str) -> Option<Vec<Part>> {
    let mut parts = Vec::new();
    let mut operand = Vec::<&Token>::new();
    let mut literal = false;
    let mut depth = 0_i32;
    for token in segment {
        let text = token.text(source);
        match text {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth -= 1,
            _ => {}
        }
        if depth == 0 && text == "+" {
            literal |= push_operand(&operand, source, &mut parts)?;
            operand.clear();
            continue;
        }
        if depth == 0 && !operand_token(token, text) {
            return None;
        }
        operand.push(token);
    }
    literal |= push_operand(&operand, source, &mut parts)?;
    literal.then_some(parts)
}

fn operand_token(token: &Token, text: &str) -> bool {
    matches!(
        token.kind,
        TokenKind::Identifier | TokenKind::String | TokenKind::Number
    ) || matches!(text, "." | "?" | "!" | ")" | "]")
}

/// Appends one operand; returns whether it was a string literal.
fn push_operand(operand: &[&Token], source: &str, parts: &mut Vec<Part>) -> Option<bool> {
    match operand {
        [] => None,
        [token] if token.kind == TokenKind::String => {
            parts.extend(string_parts(token.text(source))?);
            Some(true)
        }
        [token] if token.kind == TokenKind::Number => {
            parts.push(Part::Text(token.text(source).to_owned()));
            Some(false)
        }
        _ => {
            parts.push(Part::Dynamic);
            Some(false)
        }
    }
}

/// A string literal's text and interpolations, quotes and prefixes removed.
fn string_parts(raw: &str) -> Option<Vec<Part>> {
    let trimmed = raw.trim();
    let start = trimmed.find(['"', '\'', '`'])?;
    let mark = trimmed[start..].chars().next()?;
    let body = &trimmed[start + mark.len_utf8()..];
    let body = &body[..body.rfind(mark)?];
    let mut parts = Vec::new();
    let mut rest = body;
    while let Some(open) = [rest.find("${"), rest.find("#{")]
        .into_iter()
        .flatten()
        .min()
    {
        if open > 0 {
            parts.push(Part::Text(rest[..open].to_owned()));
        }
        parts.push(Part::Dynamic);
        let inner = &rest[open + 2..];
        let Some(close) = closing_brace(inner) else {
            return Some(parts);
        };
        rest = &inner[close + 1..];
    }
    if !rest.is_empty() {
        parts.push(Part::Text(rest.to_owned()));
    }
    Some(parts)
}

fn closing_brace(text: &str) -> Option<usize> {
    let mut depth = 0_usize;
    for (index, character) in text.char_indices() {
        match character {
            '{' => depth += 1,
            '}' if depth == 0 => return Some(index),
            '}' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// The path segments a URL names once its origin is removed. A relative
/// path, or a computed value not followed by `/`, names no route.
fn client_url(parts: Vec<Part>) -> Option<ClientUrl> {
    let mut parts = merge(parts).into_iter().peekable();
    let mut base_prefix = false;
    let mut path = Vec::new();
    match parts.next()? {
        Part::Dynamic => match parts.next()? {
            Part::Text(text) if text.starts_with('/') => {
                base_prefix = true;
                path.push(Part::Text(text));
            }
            _ => return None,
        },
        Part::Text(text) => {
            let Some(after) = strip_scheme(&text) else {
                if !text.starts_with('/') {
                    return None;
                }
                path.push(Part::Text(text));
                path.extend(parts);
                return Some(build(base_prefix, path));
            };
            let mut host = after.to_owned();
            while !host.contains('/') {
                match parts.next() {
                    Some(Part::Text(text)) => host.push_str(&text),
                    Some(Part::Dynamic) => base_prefix = true,
                    None => return Some(build(base_prefix, Vec::new())),
                }
            }
            path.push(Part::Text(host[host.find('/')?..].to_owned()));
        }
    }
    path.extend(parts);
    Some(build(base_prefix, path))
}

fn strip_scheme(text: &str) -> Option<&str> {
    ["https://", "http://", "//"]
        .iter()
        .find_map(|scheme| text.strip_prefix(scheme))
}

fn merge(parts: Vec<Part>) -> Vec<Part> {
    let mut merged = Vec::<Part>::new();
    for part in parts {
        match (merged.last_mut(), part) {
            (Some(Part::Text(previous)), Part::Text(text)) => previous.push_str(&text),
            (_, part) => merged.push(part),
        }
    }
    merged
}

fn build(base_prefix: bool, path: Vec<Part>) -> ClientUrl {
    let mut segments = Vec::new();
    let mut text = String::new();
    let mut dynamic = false;
    let mut trailing_slash = false;
    'parts: for part in path {
        match part {
            Part::Dynamic => {
                dynamic = true;
                trailing_slash = false;
            }
            Part::Text(value) => {
                let path = value.split(['?', '#']).next().unwrap_or_default();
                if !path.is_empty() {
                    trailing_slash = path.ends_with('/');
                }
                for (index, piece) in value.split('/').enumerate() {
                    if index > 0 {
                        finish(&mut segments, &mut text, &mut dynamic);
                    }
                    if let Some(end) = piece.find(['?', '#']) {
                        text.push_str(&piece[..end]);
                        break 'parts;
                    }
                    text.push_str(piece);
                }
            }
        }
    }
    finish(&mut segments, &mut text, &mut dynamic);
    ClientUrl {
        base_prefix,
        segments,
        trailing_slash,
    }
}

fn finish(segments: &mut Vec<Segment>, text: &mut String, dynamic: &mut bool) {
    if *dynamic {
        segments.push(Segment::Dynamic);
    } else if !text.is_empty() {
        segments.push(Segment::Static(std::mem::take(text)));
    }
    text.clear();
    *dynamic = false;
}
