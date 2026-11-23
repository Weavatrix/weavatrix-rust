use super::lex::Scanner;
use super::link::take_link;
use super::model::{Diagram, Element, MAX_EDGES, Relation};
use super::span::span_for;

pub(super) enum StatementResult {
    Parsed,
    Limit,
    Invalid,
}

pub(super) fn parse_statement(
    path: &str,
    raw: &str,
    scanner: &mut Scanner<'_>,
    diagram: &mut Diagram,
    group: Option<&String>,
) -> StatementResult {
    let Some(mut sources) = parse_node_list(path, raw, scanner, diagram, group) else {
        return StatementResult::Invalid;
    };
    while let Some(edge) = take_link(scanner) {
        let Some(targets) = parse_node_list(path, raw, scanner, diagram, group) else {
            return StatementResult::Invalid;
        };
        let Some(extra) = sources.len().checked_mul(targets.len()) else {
            return StatementResult::Limit;
        };
        if diagram.relations.len().saturating_add(extra) > MAX_EDGES {
            return StatementResult::Limit;
        }
        let occurrence = u32::try_from(diagram.relations.len()).unwrap_or(u32::MAX);
        let span = span_for(path, raw, edge.start, scanner.absolute());
        for from in &sources {
            for to in &targets {
                diagram.relations.push(Relation {
                    from: from.clone(),
                    to: to.clone(),
                    label: edge.label.clone(),
                    marker: edge.marker.clone(),
                    occurrence,
                    span: span.clone(),
                });
            }
        }
        sources = targets;
    }
    StatementResult::Parsed
}

pub(super) fn take_until(scanner: &mut Scanner<'_>, close: char) -> Option<String> {
    let start = scanner.position();
    while !scanner.eof() {
        if scanner.peek_char() == Some('"') || scanner.peek_char() == Some('\'') {
            scanner.take_quoted()?;
            continue;
        }
        if scanner.peek_char() == Some(close) {
            let collected = scanner.slice(start, scanner.position()).to_owned();
            scanner.bump(close.len_utf8());
            while matches!(scanner.peek_char(), Some(']' | ')' | '}')) {
                scanner.bump(1);
            }
            return Some(trim_shape_label(&collected));
        }
        scanner.bump(scanner.peek_char()?.len_utf8());
    }
    None
}

fn parse_node_list(
    path: &str,
    raw: &str,
    scanner: &mut Scanner<'_>,
    diagram: &mut Diagram,
    group: Option<&String>,
) -> Option<Vec<String>> {
    let mut nodes = vec![parse_node(path, raw, scanner, diagram, group)?];
    while scanner.eat("&") {
        nodes.push(parse_node(path, raw, scanner, diagram, group)?);
    }
    Some(nodes)
}

fn parse_node(
    path: &str,
    raw: &str,
    scanner: &mut Scanner<'_>,
    diagram: &mut Diagram,
    group: Option<&String>,
) -> Option<String> {
    scanner.skip_trivia();
    let start = scanner.absolute();
    let id = scanner.take_ident()?;
    let explicit = take_shape(scanner);
    let label = explicit.clone().unwrap_or_else(|| id.clone());
    if let Some(existing) = diagram.elements.iter_mut().find(|element| element.id == id) {
        if explicit.is_some() {
            existing.label = label;
        }
        return Some(id);
    }
    diagram.elements.push(Element {
        id: id.clone(),
        label,
        span: span_for(path, raw, start, scanner.absolute()),
        group: group.cloned(),
    });
    Some(id)
}

fn take_shape(scanner: &mut Scanner<'_>) -> Option<String> {
    scanner.skip_ws();
    let open = scanner.peek_char()?;
    if !matches!(open, '[' | '(' | '{' | '>') {
        return None;
    }
    scanner.bump(open.len_utf8());
    while matches!(scanner.peek_char(), Some('[' | '(' | '{')) {
        scanner.bump(1);
    }
    let close = match open {
        '[' | '>' => ']',
        '(' => ')',
        '{' => '}',
        _ => return None,
    };
    take_until(scanner, close)
}

fn trim_shape_label(label: &str) -> String {
    label
        .trim()
        .trim_matches(|character| {
            matches!(character, '"' | '\'' | '[' | ']' | '(' | ')' | '{' | '}')
        })
        .to_owned()
}
