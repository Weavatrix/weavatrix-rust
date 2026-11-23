//! `n8n_context`: dependencies, expression sites and consumers of one n8n
//! node or workflow, each section bounded by `max_related`.

use super::{related, view};
use crate::engine::RepositoryState;
use crate::operations::{arg_str, optional_str, optional_u64, reject_unknown_arguments};
use blazingly_json::{Value, json};
use weavatrix_graph::Node;

pub(super) fn context(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    reject_unknown_arguments("n8n_context", args, &["label", "task", "max_related"])?;
    let label = arg_str(args, "label")?;
    let task = optional_str(args, "task")?.unwrap_or("inspect");
    let max_related = usize::try_from(optional_u64(args, "max_related")?.unwrap_or(24))
        .map_err(|_| "max_related is too large")?;
    if max_related == 0 || max_related > 200 {
        return Err("max_related must be between 1 and 200".to_owned());
    }
    let node = match related::resolve(state, label)? {
        Ok(node) => node,
        Err(empty) => return Ok(empty),
    };
    let domains = related::owned(state, node);
    let dependencies = Section::bound(
        domains.iter().filter(|item| {
            matches!(
                item["relation"].as_str(),
                Some("depends_on_output" | "reads_field" | "calls_workflow" | "configured_with")
            )
        }),
        max_related,
    );
    let expressions = Section::bound(
        domains.iter().filter(|item| {
            item["relation"].as_str() == Some("reads_field")
                || item["name"]
                    .as_str()
                    .is_some_and(|name| name.contains('.') || name.starts_with('$'))
        }),
        max_related,
    );
    let consumers = Section::bound(related::consumers(state, node).iter(), max_related);
    let unknown = gaps(&domains);
    let sections = [&dependencies, &expressions, &consumers];
    let truncated = sections.iter().any(|section| section.cut());
    let found = sections.iter().map(|section| section.found).sum::<usize>();
    let shown = sections
        .iter()
        .map(|section| section.rows.len())
        .sum::<usize>();
    Ok(json!({
        "selected": {
            "id": node.id,
            "label": node.label,
            "kind": node.kind,
            "span": node.span
        },
        "task": task,
        "dependencies": dependencies.rows,
        "expressions": expressions.rows,
        "consumers": consumers.rows,
        "fragments": selected_fragments(state, node),
        "gaps": unknown,
        "coverage": view::coverage_from(state, node.span.as_ref().map(|span| span.file.as_str())),
        "bounds": {
            "truncated": truncated,
            "found": found,
            "shown": shown,
            "reasons": if truncated { vec!["max_related"] } else { Vec::<&str>::new() },
            "revision": state.snapshot().revision,
            "complete": !truncated && unknown.len() == 1,
            "runtime": false
        }
    }))
}

/// One bounded section: the rows shown and how many there were.
struct Section {
    rows: Vec<Value>,
    found: usize,
}

impl Section {
    fn bound<'a>(items: impl Iterator<Item = &'a Value>, max: usize) -> Self {
        let all = items.cloned().collect::<Vec<_>>();
        let found = all.len();
        Self {
            rows: all.into_iter().take(max).collect(),
            found,
        }
    }

    /// Cut only when rows were left out; exactly `max` rows is complete.
    fn cut(&self) -> bool {
        self.found > self.rows.len()
    }
}

fn gaps(domains: &[Value]) -> Vec<String> {
    let mut unknown = vec!["runtime response shape is not provided".to_owned()];
    for name in domains.iter().filter_map(|item| item["name"].as_str()) {
        if name.starts_with("unresolved:")
            || name.contains(":dynamic")
            || name == "semantics:unsupported"
            || name == "semantics:structure_only"
        {
            unknown.push(name.to_owned());
        }
    }
    unknown.sort();
    unknown.dedup();
    unknown
}

fn selected_fragments(state: &RepositoryState, node: &Node) -> Vec<Value> {
    if node.span.is_none() {
        return Vec::new();
    }
    let Ok(source) = crate::operations::source::read_source(
        state,
        &json!({
            "label": node.id.as_str(),
            "before": 1,
            "after": 12
        }),
    ) else {
        return Vec::new();
    };
    let lines = source["lines"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|line| {
            let text = line["text"].as_str()?;
            if looks_secret_line(text) {
                return Some(json!({
                    "line": line["line"],
                    "text": "[redacted]"
                }));
            }
            Some(line.clone())
        })
        .take(16)
        .collect::<Vec<_>>();
    if lines.is_empty() {
        Vec::new()
    } else {
        vec![json!({
            "path": source["path"],
            "start_line": source["start_line"],
            "lines": lines
        })]
    }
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
