//! The selected node's own YAML lines, and nothing of its neighbours.

use crate::engine::RepositoryState;
use blazingly_json::{Value, json};
use weavatrix_graph::{Node, SourceSpan};

/// Longest fragment shown before it is cut and marked `truncated`.
pub(super) const FRAGMENT_LINES: u32 = 40;
/// Lines read back from the span end to find the node's last line.
const TAIL_LINES: u32 = 16;

/// The fragment of `node`, and whether it was cut at [`FRAGMENT_LINES`].
pub(super) fn selected(state: &RepositoryState, node: &Node) -> (Vec<Value>, bool) {
    let Some(span) = node.span.as_ref() else {
        return (Vec::new(), false);
    };
    let tail_from = span
        .end
        .line
        .saturating_sub(TAIL_LINES)
        .max(span.start.line);
    let Ok(tail) = read(state, span, tail_from, span.end.line) else {
        return (Vec::new(), false);
    };
    let last = last_line(span, tail["lines"].as_array().map_or(&[], Vec::as_slice));
    let cut = last - span.start.line + 1 > FRAGMENT_LINES;
    let shown_last = if cut {
        span.start.line + FRAGMENT_LINES - 1
    } else {
        last
    };
    let Ok(shown) = read(state, span, span.start.line, shown_last) else {
        return (Vec::new(), false);
    };
    let lines = shown["lines"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|line| {
            if line["text"]
                .as_str()
                .is_some_and(crate::language::dify_secret_label)
            {
                json!({"line": line["line"], "text": "[redacted]"})
            } else {
                line.clone()
            }
        })
        .collect::<Vec<_>>();
    if lines.is_empty() {
        return (Vec::new(), false);
    }
    (
        vec![json!({
            "path": shown["path"],
            "start_line": span.start.line,
            "end_line": shown_last,
            "node_end_line": last,
            "truncated": cut,
            "lines": lines
        })],
        cut,
    )
}

fn read(
    state: &RepositoryState,
    span: &SourceSpan,
    from: u32,
    through: u32,
) -> Result<Value, String> {
    crate::operations::source::read_source(
        state,
        &json!({
            "path": span.file.as_str(),
            "start_line": from,
            "before": 0,
            "after": through.saturating_sub(from)
        }),
    )
}

/// The node's last line. The span end is exclusive: when it sits in the
/// indentation of the next line (the next sibling's `- data:`), that line
/// belongs to the neighbour. Trailing blank lines are not part of the node.
fn last_line(span: &SourceSpan, tail: &[Value]) -> u32 {
    let text_of = |number: u32| {
        tail.iter()
            .find(|line| line["line"].as_u64() == Some(u64::from(number)))
            .and_then(|line| line["text"].as_str())
    };
    let prefix = usize::try_from(span.end.column.saturating_sub(1)).unwrap_or(usize::MAX);
    let end_is_exclusive = text_of(span.end.line).is_none_or(|text| {
        text.as_bytes()
            .iter()
            .take(prefix)
            .all(u8::is_ascii_whitespace)
    });
    let mut last = if end_is_exclusive && span.end.line > span.start.line {
        span.end.line - 1
    } else {
        span.end.line
    };
    while last > span.start.line && text_of(last).is_some_and(|text| text.trim().is_empty()) {
        last -= 1;
    }
    last
}
