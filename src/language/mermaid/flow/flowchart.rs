use super::lex::Scanner;
use super::model::{Completeness, Diagram, Group, MAX_EDGES, MAX_NODES, Region};
use super::span::{file_span, span_for};
use crate::model::Diagnostic;

pub(super) fn parse(path: &str, raw: &str, region: &Region) -> Diagram {
    let text = &raw[region.start..region.end];
    let mut scanner = Scanner::new(text, region.start);
    let mut diagram = Diagram {
        key: format!("{path}#{}", region.index),
        direction: String::new(),
        kind: "flowchart".into(),
        completeness: Completeness::Full,
        span: span_for(path, raw, region.start, region.end),
        elements: Vec::new(),
        groups: Vec::new(),
        relations: Vec::new(),
        diagnostics: Vec::new(),
    };
    skip_preamble(&mut scanner);
    let header_at = scanner.absolute();
    if let Err(keyword) = parse_header(&mut scanner, &mut diagram) {
        unsupported(&mut diagram, path, raw, header_at, keyword.as_deref());
        return diagram;
    }
    let mut groups = Vec::<String>::new();
    while !scanner.eof() {
        scanner.skip_trivia();
        if scanner.eof() {
            break;
        }
        if matches!(scanner.peek_char(), Some('\n' | '\r' | ';')) {
            scanner.bump(1);
            continue;
        }
        if skip_directive(&mut scanner) {
            continue;
        }
        if scanner.keyword("end") {
            groups.pop();
            continue;
        }
        if scanner.keyword("subgraph") {
            if let Some(group) = parse_subgraph(path, raw, &mut scanner) {
                groups.push(group.id.clone());
                diagram.groups.push(group);
            } else {
                mark_partial(
                    &mut diagram,
                    path,
                    raw,
                    scanner.absolute(),
                    "invalid subgraph",
                );
            }
            continue;
        }
        match super::edges::parse_statement(path, raw, &mut scanner, &mut diagram, groups.last()) {
            super::edges::StatementResult::Parsed => {}
            super::edges::StatementResult::Limit => {
                note(
                    &mut diagram,
                    path,
                    raw,
                    scanner.absolute(),
                    "mermaid.limit",
                    "diagram analysis stopped at a declared limit",
                );
                diagram.completeness = Completeness::Partial;
                break;
            }
            super::edges::StatementResult::Invalid => {
                mark_partial(
                    &mut diagram,
                    path,
                    raw,
                    scanner.absolute(),
                    "unsupported flowchart statement",
                );
                scanner.skip_line();
            }
        }
        if diagram.elements.len() > MAX_NODES || diagram.relations.len() > MAX_EDGES {
            note(
                &mut diagram,
                path,
                raw,
                scanner.absolute(),
                "mermaid.limit",
                "diagram analysis stopped at a declared limit",
            );
            diagram.completeness = Completeness::Partial;
            break;
        }
    }
    diagram
}

/// Only flowcharts are read. Another diagram type stays listed with its own
/// kind and no elements rather than keywords as nodes.
fn unsupported(
    diagram: &mut Diagram,
    path: &str,
    raw: &str,
    header_at: usize,
    keyword: Option<&str>,
) {
    let message = match keyword {
        Some(name) if other_diagram(name) => {
            name.clone_into(&mut diagram.kind);
            format!("{name} is not a flowchart; its elements are not extracted")
        }
        _ => {
            diagram.kind = "unknown".into();
            "diagram is missing a flowchart or graph header".to_owned()
        }
    };
    note(
        diagram,
        path,
        raw,
        header_at,
        "mermaid.unsupported",
        &message,
    );
    diagram.completeness = Completeness::Unsupported;
}

/// Blank lines, `%%` comments, `%%{init}%%` directives, and a leading
/// `---` front-matter block come before the header.
fn skip_preamble(scanner: &mut Scanner<'_>) {
    loop {
        scanner.skip_trivia();
        if matches!(scanner.peek_char(), Some('\n' | '\r')) {
            scanner.bump(1);
            continue;
        }
        if scanner.starts_with("---") {
            scanner.skip_line();
            while !scanner.eof() {
                let closes = scanner.rest().split('\n').next().unwrap_or("").trim() == "---";
                scanner.skip_line();
                if closes {
                    break;
                }
            }
            continue;
        }
        return;
    }
}

/// `Err` carries the first word when it is not `flowchart` or `graph`.
fn parse_header(scanner: &mut Scanner<'_>, diagram: &mut Diagram) -> Result<(), Option<String>> {
    if scanner.keyword("flowchart") {
        diagram.kind = "flowchart".into();
    } else if scanner.keyword("graph") {
        diagram.kind = "graph".into();
    } else {
        return Err(scanner.take_ident());
    }
    scanner.skip_ws();
    if let Some(direction) = scanner.take_ident()
        && matches!(direction.as_str(), "TB" | "TD" | "BT" | "RL" | "LR")
    {
        diagram.direction = direction;
    }
    Ok(())
}

fn other_diagram(keyword: &str) -> bool {
    matches!(
        keyword,
        "sequenceDiagram"
            | "classDiagram"
            | "classDiagram-v2"
            | "stateDiagram"
            | "stateDiagram-v2"
            | "erDiagram"
            | "journey"
            | "gantt"
            | "pie"
            | "quadrantChart"
            | "requirementDiagram"
            | "gitGraph"
            | "mindmap"
            | "timeline"
            | "zenuml"
            | "sankey-beta"
            | "xychart-beta"
            | "block-beta"
            | "packet-beta"
            | "kanban"
            | "architecture-beta"
            | "radar-beta"
    ) || keyword.starts_with("C4")
}

fn skip_directive(scanner: &mut Scanner<'_>) -> bool {
    if scanner.keyword("classDef")
        || scanner.keyword("class")
        || scanner.keyword("style")
        || scanner.keyword("linkStyle")
        || scanner.keyword("click")
        || scanner.keyword("direction")
    {
        scanner.skip_line();
        true
    } else {
        false
    }
}

fn parse_subgraph(path: &str, raw: &str, scanner: &mut Scanner<'_>) -> Option<Group> {
    let start = scanner.absolute();
    let id = scanner.take_ident()?;
    scanner.skip_ws();
    let title = if scanner.eat("[") {
        let title = super::edges::take_until(scanner, ']')?;
        scanner.eat("]");
        title
    } else {
        id.clone()
    };
    Some(Group {
        id,
        title,
        span: span_for(path, raw, start, scanner.absolute()),
    })
}

fn mark_partial(diagram: &mut Diagram, path: &str, raw: &str, start: usize, message: &str) {
    diagram.completeness = Completeness::Partial;
    note(diagram, path, raw, start, "mermaid.unsupported", message);
}

fn note(diagram: &mut Diagram, path: &str, raw: &str, start: usize, code: &str, message: &str) {
    diagram.diagnostics.push(Diagnostic {
        code: code.into(),
        message: message.into(),
        span: Some(if start < raw.len() {
            span_for(path, raw, start, start.saturating_add(1))
        } else {
            file_span(path)
        }),
    });
}
