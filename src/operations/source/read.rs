//! Bounded worktree text around a node span or a start line.

use crate::engine::RepositoryState;
use crate::operations::occurrence::repo_relative_file;
use crate::operations::{arg_str, optional_str, optional_u64};
use blazingly_json::{Value, json};
use std::fs;

/// The lines `read_source` returns around a span or a start line.
#[derive(Clone, Copy)]
struct Window {
    start_line: Option<u64>,
    before: u64,
    after: u64,
    /// `after` counts from the span's last line instead of its first.
    after_span: bool,
}

pub fn read_source(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    let after = optional_u64(args, "after")?;
    let window = Window {
        start_line: optional_u64(args, "start_line")?,
        before: optional_u64(args, "before")?.unwrap_or(3),
        after: after.unwrap_or(40),
        // A caller's `after` adds lines below the node's span. Without it the
        // window keeps its default: 40 lines from the span start, or the whole
        // span when that is longer.
        after_span: after.is_some(),
    };
    let budget = crate::operations::token_budget::requested(args)?;
    match (optional_str(args, "label")?, optional_str(args, "path")?) {
        (Some(_), Some(_)) => Err("pass label or path to read_source, not both".to_owned()),
        (Some(label), None) => read_node(state, label, window, budget),
        (None, _) => read_window(state, arg_str(args, "path")?, None, window, budget),
    }
}

/// The span of one node with `before` lines above it and `after` lines
/// counted from the span start, never shorter than the span itself.
pub(super) fn node_excerpt(
    state: &RepositoryState,
    label: &str,
    before: u64,
    after: u64,
) -> Result<Value, String> {
    let window = Window {
        start_line: None,
        before,
        after,
        after_span: false,
    };
    read_node(state, label, window, None)
}

/// Keep a short definition preview for a related symbol, with a line to
/// resume at when the full definition extends beyond the preview.
pub(super) fn related_excerpt(
    state: &RepositoryState,
    span: &weavatrix_graph::SourceSpan,
) -> Result<Value, String> {
    let start = u64::from(span.start.line);
    let end = u64::from(span.end.line);
    let window = Window {
        start_line: Some(start),
        before: 2,
        after: end.saturating_sub(start).clamp(4, 9),
        after_span: false,
    };
    let mut source = read_window(state, &span.file, None, window, None)?;
    if end > start.saturating_add(window.after)
        && let Some(object) = source.as_object_mut()
    {
        object.insert("next_line".to_owned(), json!(start + window.after + 1));
    }
    Ok(source)
}

fn read_node(
    state: &RepositoryState,
    label: &str,
    window: Window,
    budget: Option<usize>,
) -> Result<Value, String> {
    let index = state.resolve_node(label)?;
    let node = state.node(index)?;
    let span = node
        .span
        .as_ref()
        .ok_or_else(|| format!("node has no source span: {}", node.id))?;
    let anchor = (u64::from(span.start.line), u64::from(span.end.line));
    read_window(state, &span.file, Some(anchor), window, budget)
}

fn read_window(
    state: &RepositoryState,
    relative: &str,
    anchor: Option<(u64, u64)>,
    window: Window,
    budget: Option<usize>,
) -> Result<Value, String> {
    let path = repo_relative_file(state.root(), relative)?;
    let text = fs::read_to_string(&path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let start = window
        .start_line
        .or_else(|| anchor.map(|(start, _)| start))
        .unwrap_or(1);
    let first = start.saturating_sub(window.before).max(1);
    let contextual_last = start.saturating_add(window.after);
    let last = match (window.start_line, anchor) {
        (None, Some((_, end))) if window.after_span => end.saturating_add(window.after),
        (None, Some((_, end))) => contextual_last.max(end),
        _ => contextual_last,
    };
    let lines = text
        .lines()
        .enumerate()
        .filter_map(|(offset, line)| {
            let number = u64::try_from(offset).ok()?.saturating_add(1);
            (number >= first && number <= last).then(|| json!({"line": number, "text": line}))
        })
        .collect::<Vec<_>>();
    let mut report = json!({
        "path": relative.replace('\\', "/"),
        "start_line": first,
        "end_line": lines.last().and_then(|line| line["line"].as_u64()).unwrap_or(0),
        "lines": lines
    });
    crate::operations::token_budget::fit(&mut report, budget, &["/lines"]);
    if budget.is_some() {
        let end = report["lines"]
            .as_array()
            .and_then(|lines| lines.last())
            .and_then(|line| line["line"].as_u64())
            .unwrap_or(0);
        if let Some(object) = report.as_object_mut() {
            object.insert("end_line".to_owned(), json!(end));
        }
    }
    Ok(report)
}
