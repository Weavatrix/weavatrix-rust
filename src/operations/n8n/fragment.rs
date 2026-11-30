//! The selected node's own JSON object from the export, and nothing of its
//! neighbours. n8n writes `parameters` before `id`, `name` and `type`, so the
//! node is found by its enclosing braces, never by the line of its name.

use super::extent::{object_around, offset_of, root_object};
use super::render::{CODE_KEYS, Rendered, render};
use crate::engine::RepositoryState;
use blazingly_json::{Value, json};
use weavatrix_graph::Node;

/// Lines of the object shown, and how many of them come from its end.
const MAX_LINES: usize = 40;
const TAIL_LINES: usize = 10;
/// Characters of one line shown; a longer line is cut after a whole token.
const LINE_CHARS: usize = 800;
/// Lines of a code parameter shown, and how many of them come from its end.
const CODE_LINES: usize = 40;
const CODE_TAIL: usize = 10;
const CODE_LINE_CHARS: usize = 240;

/// The fragment of `node`, and whether anything of the object was left out.
pub(super) fn selected(state: &RepositoryState, node: &Node) -> (Vec<Value>, bool) {
    build(state, node).map_or((Vec::new(), false), |(fragment, cut)| (vec![fragment], cut))
}

fn build(state: &RepositoryState, node: &Node) -> Option<(Value, bool)> {
    let span = node.span.as_ref()?;
    let is_workflow = match node.kind.as_str() {
        "n8n.node" => false,
        "n8n.workflow" => true,
        _ => return None,
    };
    let path = crate::operations::occurrence::repo_relative_file(state.root(), &span.file).ok()?;
    let raw = std::fs::read_to_string(path).ok()?;
    let (start, end) = if is_workflow {
        root_object(&raw)?
    } else {
        let at = offset_of(&raw, span.start.line, span.start.column)?;
        object_around(&raw, at)?
    };
    let object = &raw[start..end];
    let parsed = blazingly_json::from_str::<Value>(object).ok()?;
    // The file may have changed since the index was built.
    let named = parsed.get("name").and_then(Value::as_str);
    if named.is_some_and(|name| name != node.label) || (named.is_none() && !is_workflow) {
        return None;
    }
    let rendered = render(object, is_workflow)?;
    let before = &raw[..start];
    let first = 1 + u32::try_from(before.matches('\n').count()).ok()?;
    let lead = &before[before.rfind('\n').map_or(0, |index| index + 1)..];
    let indent = if lead.trim().is_empty() { lead } else { "" };
    let rows = physical_lines(&rendered);
    let last = first + u32::try_from(rows.len()).ok()?.saturating_sub(1);
    let code = code_of(&parsed, &rendered, first);
    let text_cut = rows.iter().any(|(_, cut)| *cut)
        || rendered
            .shortened
            .iter()
            .any(|item| !(code.is_some() && CODE_KEYS.contains(&item.key.as_str())));
    let (lines, omitted) = line_values(&rows, first, indent);
    let cut =
        omitted > 0 || text_cut || code.as_ref().is_some_and(|code| code["truncated"] == true);
    let mut fragment = json!({
        "path": span.file.replace('\\', "/"),
        "start_line": first,
        "start_column": lead.chars().count() + 1,
        "end_line": last,
        "truncated": cut,
        "lines": lines
    });
    if let Some(object) = fragment.as_object_mut() {
        if !is_workflow {
            object.insert("node".to_owned(), identity(&parsed));
        }
        if !rendered.shortened.is_empty() {
            let shortened = rendered.shortened.iter().map(|item| {
                json!({"line": first + item.line, "key": item.key, "chars_omitted": item.chars})
            });
            object.insert("shortened".to_owned(), Value::Array(shortened.collect()));
        }
        if let Some(code) = code {
            object.insert("code".to_owned(), code);
        }
    }
    Some((fragment, cut))
}

fn identity(parsed: &Value) -> Value {
    let field = |key: &str| parsed.get(key).cloned().unwrap_or(Value::Null);
    json!({
        "id": field("id"),
        "name": field("name"),
        "type": field("type"),
        "type_version": field("typeVersion")
    })
}

/// The rendered object split into lines, each cut after a whole token when it
/// is longer than [`LINE_CHARS`]. The flag says the line was cut.
fn physical_lines(rendered: &Rendered) -> Vec<(String, bool)> {
    let mut from = 0;
    rendered
        .text
        .split('\n')
        .map(|piece| {
            let begin = from;
            from += piece.len() + 1;
            let piece = piece.trim_end_matches('\r');
            let Some((limit, _)) = piece.char_indices().nth(LINE_CHARS) else {
                return (piece.to_owned(), false);
            };
            let inside = rendered.cuts.partition_point(|cut| *cut <= begin + limit);
            let shown = rendered
                .cuts
                .get(inside.wrapping_sub(1))
                .filter(|cut| **cut > begin)
                .map_or(limit, |cut| cut - begin);
            (piece[..shown].to_owned(), true)
        })
        .collect()
}

fn line_values(rows: &[(String, bool)], first: u32, indent: &str) -> (Vec<Value>, usize) {
    let row = |index: usize| {
        let (text, cut) = &rows[index];
        let text = if index == 0 {
            format!("{indent}{text}")
        } else {
            text.clone()
        };
        let number = first + u32::try_from(index).unwrap_or(0);
        if *cut {
            json!({"line": number, "text": text, "text_truncated": true})
        } else {
            json!({"line": number, "text": text})
        }
    };
    if rows.len() <= MAX_LINES {
        return ((0..rows.len()).map(row).collect(), 0);
    }
    let head = MAX_LINES - TAIL_LINES;
    let skipped = rows.len() - MAX_LINES;
    let mut lines = (0..head).map(row).collect::<Vec<_>>();
    lines.push(json!({
        "omitted": skipped,
        "from_line": first + u32::try_from(head).unwrap_or(0),
        "to_line": first + u32::try_from(rows.len() - TAIL_LINES - 1).unwrap_or(0)
    }));
    lines.extend((rows.len() - TAIL_LINES..rows.len()).map(row));
    (lines, skipped)
}

/// The code of a Code node, decoded: one entry per line of the program.
fn code_of(parsed: &Value, rendered: &Rendered, first: u32) -> Option<Value> {
    let parameters = parsed.get("parameters")?;
    let (key, source) = CODE_KEYS.iter().find_map(|key| {
        parameters
            .get(*key)
            .and_then(Value::as_str)
            .map(|source| (*key, source))
    })?;
    let rows = source.lines().collect::<Vec<_>>();
    let entry = |index: usize| {
        let text = rows[index];
        let number = index + 1;
        if looks_secret_line(text) {
            return json!({"n": number, "text": "[redacted]"});
        }
        if let Some((limit, _)) = text.char_indices().nth(CODE_LINE_CHARS) {
            json!({"n": number, "text": &text[..limit], "text_truncated": true})
        } else {
            json!({"n": number, "text": text})
        }
    };
    let mut lines = Vec::new();
    let omitted = rows.len().saturating_sub(CODE_LINES);
    if omitted == 0 {
        lines.extend((0..rows.len()).map(entry));
    } else {
        lines.extend((0..CODE_LINES - CODE_TAIL).map(entry));
        lines.push(json!({
            "omitted": omitted,
            "from": CODE_LINES - CODE_TAIL + 1,
            "to": rows.len() - CODE_TAIL
        }));
        lines.extend((rows.len() - CODE_TAIL..rows.len()).map(entry));
    }
    let cut = omitted > 0 || lines.iter().any(|line| line["text_truncated"] == true);
    Some(json!({
        "parameter": key,
        "language": if key == "pythonCode" { "python" } else { "javascript" },
        "start_line": first + rendered.code_line.unwrap_or(0),
        "total_lines": rows.len(),
        "truncated": cut,
        "lines": lines
    }))
}

fn looks_secret_line(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("password")
        || lower.contains("token")
        || lower.contains("secret")
        || lower.contains("api_key")
        || lower.contains("apikey")
        || lower.contains("authorization")
        || (lower.contains("://") && lower.contains('@'))
}
