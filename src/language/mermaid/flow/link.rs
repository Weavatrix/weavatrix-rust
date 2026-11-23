//! Mermaid flowchart link tokens. A link is an optional head (`<`, `o`, `x`),
//! a stroke (`--`/`---`/`---->`, `-.-`/`-...->`, `==`/`===>`, `~~~`), an
//! optional tail (`>`, `o`, `x`), inline text (`-- text -->`, `-. text .->`,
//! `== text ==>`), and an optional `|text|` label. Every search stays on the
//! current line, so a link can never borrow a node from a later statement.

use super::lex::Scanner;

pub(super) struct LinkTok {
    pub start: usize,
    pub label: String,
    pub marker: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stroke {
    Solid,
    Dotted,
    Thick,
    Invisible,
}

struct Body {
    stroke: Stroke,
    end: usize,
    text: Option<String>,
    tail: Option<u8>,
}

pub(super) fn take_link(scanner: &mut Scanner<'_>) -> Option<LinkTok> {
    scanner.skip_ws();
    let start = scanner.absolute();
    let line = current_line(scanner.rest());
    let bytes = line.as_bytes();
    let head = match bytes.first() {
        Some(b'<') => true,
        Some(b'o' | b'x') => matches!(bytes.get(1), Some(b'-' | b'=')),
        _ => false,
    };
    let body = body(line, usize::from(head))?;
    scanner.bump(body.end);
    scanner.skip_ws();
    let piped = if scanner.peek_char() == Some('|') {
        scanner.bump(1);
        super::edges::take_until(scanner, '|')
    } else {
        None
    };
    let marker = marker(head, &body).to_owned();
    let label = body.text.or(piped).unwrap_or_default();
    Some(LinkTok {
        start,
        label: label.trim().trim_matches('"').to_owned(),
        marker,
    })
}

fn marker(head: bool, body: &Body) -> &'static str {
    match (head, body.tail, body.stroke) {
        (true, Some(_), _) => "bidirectional",
        (_, Some(b'o'), _) => "circle",
        (_, Some(b'x'), _) => "cross",
        (_, _, Stroke::Invisible) => "invisible",
        (_, _, Stroke::Dotted) => "dotted",
        (_, _, Stroke::Thick) => "thick",
        (_, Some(_), Stroke::Solid) => "arrow",
        (_, None, Stroke::Solid) => "line",
    }
}

fn current_line(rest: &str) -> &str {
    rest.split('\n').next().unwrap_or("").trim_end_matches('\r')
}

fn body(line: &str, from: usize) -> Option<Body> {
    let bytes = line.as_bytes();
    match bytes.get(from)? {
        b'-' if bytes.get(from + 1) == Some(&b'.') => dotted(line, from + 1),
        b'-' => repeated(line, from, b'-', Stroke::Solid),
        b'=' => repeated(line, from, b'=', Stroke::Thick),
        b'~' => {
            let count = run(bytes, from, b'~');
            (count >= 3).then_some(Body {
                stroke: Stroke::Invisible,
                end: from + count,
                text: None,
                tail: None,
            })
        }
        _ => None,
    }
}

/// `--`, `---`, `---->`, `--o`, `-- text -->` and the `=` forms.
fn repeated(line: &str, from: usize, symbol: u8, stroke: Stroke) -> Option<Body> {
    let bytes = line.as_bytes();
    let count = run(bytes, from, symbol);
    let end = from + count;
    if count < 2 {
        return None;
    }
    if let Some(tail) = tail_at(bytes, end) {
        return Some(Body {
            stroke,
            end: end + 1,
            text: None,
            tail: Some(tail),
        });
    }
    if count >= 3 {
        return Some(Body {
            stroke,
            end,
            text: None,
            tail: None,
        });
    }
    if !bytes.get(end).is_some_and(u8::is_ascii_whitespace) {
        return None;
    }
    let close = [symbol, symbol];
    let offset = find(&bytes[end..], &close)?;
    let text = line[end..end + offset].trim().to_owned();
    let closing = end + offset;
    let closing_count = run(bytes, closing, symbol);
    let after = closing + closing_count;
    let tail = tail_at(bytes, after);
    if (tail.is_none() && closing_count < 3) || text.is_empty() {
        return None;
    }
    Some(Body {
        stroke,
        end: after + usize::from(tail.is_some()),
        text: Some(text),
        tail,
    })
}

/// `-.-`, `-.->`, `-...->`, and `-. text .->`; `from` is the first `.`.
fn dotted(line: &str, from: usize) -> Option<Body> {
    let bytes = line.as_bytes();
    let dots = run(bytes, from, b'.');
    let after_dots = from + dots;
    if bytes.get(after_dots) == Some(&b'-') {
        let tail = tail_at(bytes, after_dots + 1);
        return Some(Body {
            stroke: Stroke::Dotted,
            end: after_dots + 1 + usize::from(tail.is_some()),
            text: None,
            tail,
        });
    }
    if dots != 1 || !bytes.get(after_dots).is_some_and(u8::is_ascii_whitespace) {
        return None;
    }
    let offset = find(&bytes[after_dots..], b".-")?;
    let text = line[after_dots..after_dots + offset].trim().to_owned();
    let close = after_dots + offset + 2;
    let tail = tail_at(bytes, close);
    (!text.is_empty()).then_some(Body {
        stroke: Stroke::Dotted,
        end: close + usize::from(tail.is_some()),
        text: Some(text),
        tail,
    })
}

/// `>` always ends a link; `o` and `x` only when no identifier continues.
fn tail_at(bytes: &[u8], index: usize) -> Option<u8> {
    match bytes.get(index)? {
        b'>' => Some(b'>'),
        tail @ (b'o' | b'x')
            if !bytes
                .get(index + 1)
                .is_some_and(|next| next.is_ascii_alphanumeric() || *next == b'_') =>
        {
            Some(*tail)
        }
        _ => None,
    }
}

fn run(bytes: &[u8], from: usize, symbol: u8) -> usize {
    bytes
        .get(from..)
        .unwrap_or(&[])
        .iter()
        .take_while(|byte| **byte == symbol)
        .count()
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}
