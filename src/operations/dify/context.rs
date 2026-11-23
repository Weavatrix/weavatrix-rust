//! `dify_context`: one Dify node or app with its dependencies, selector
//! sites, downstream consumers, and its own YAML lines.

use super::{consumers, fragment, resolve, view};
use crate::engine::RepositoryState;
use crate::operations::{arg_str, optional_str, optional_u64, reject_unknown_arguments};
use blazingly_json::{Map, Value, json};
use weavatrix_graph::{EdgeKind, Node};

const DEPENDENCY_RELATIONS: &[&str] = &[
    "depends_on_output",
    "reads_variable",
    "writes_variable",
    "binds_input",
    "uses_model",
    "invokes_tool",
    "queries_knowledge",
];
const VARIABLE_PREFIXES: &[&str] = &[
    "selector:",
    "marker:",
    "conversation:",
    "template:",
    "binding:",
    "sys:",
];

/// One bounded list: what was found, what is shown, and whether it was cut.
struct Section {
    name: &'static str,
    shown: Vec<Value>,
    found: usize,
}

impl Section {
    fn new(name: &'static str, all: Vec<Value>, max: usize) -> Self {
        let found = all.len();
        Self {
            name,
            shown: all.into_iter().take(max).collect(),
            found,
        }
    }

    fn truncated(&self) -> bool {
        self.found > self.shown.len()
    }
}

pub(super) fn context(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    reject_unknown_arguments("dify_context", args, &["label", "task", "max_related"])?;
    let label = arg_str(args, "label")?;
    let task = optional_str(args, "task")?.unwrap_or("inspect");
    let max_related = usize::try_from(optional_u64(args, "max_related")?.unwrap_or(24))
        .map_err(|_| "max_related is too large")?;
    if max_related == 0 || max_related > 200 {
        return Err("max_related must be between 1 and 200".to_owned());
    }
    let index = match resolve::resolve(state, label)? {
        Ok(index) => index,
        Err(empty) => return Ok(empty),
    };
    let node = state.node(index)?;
    let domains = view::owned_domains(state, node.id.as_str())
        .into_iter()
        .filter(|item| !view::secret_domain(item))
        .collect::<Vec<_>>();
    let mut sections = vec![
        Section::new("dependencies", dependencies(&domains), max_related),
        Section::new("variables", variables(&domains), max_related),
        Section::new("consumers", consumers::consumers(state, index), max_related),
    ];
    if node.kind.as_str() == "dify.app" {
        sections.push(Section::new("nodes", members(state, node), max_related));
    }
    let gaps = gaps(&domains);
    let (fragments, fragment_cut) = fragment::selected(state, node);
    let mut reasons = Vec::new();
    if sections.iter().any(Section::truncated) {
        reasons.push("max_related");
    }
    if fragment_cut {
        reasons.push("fragment_lines");
    }
    let truncated = !reasons.is_empty();
    let mut per_section = Map::new();
    for section in &sections {
        per_section.insert(
            section.name.to_owned(),
            json!({
                "found": section.found,
                "shown": section.shown.len(),
                "truncated": section.truncated()
            }),
        );
    }
    let found = sections.iter().map(|section| section.found).sum::<usize>();
    let shown = sections
        .iter()
        .map(|section| section.shown.len())
        .sum::<usize>();
    let mut report = json!({
        "selected": {
            "id": node.id,
            "label": node.label,
            "kind": node.kind,
            "span": node.span
        },
        "task": task,
        "fragments": fragments,
        "gaps": gaps,
        "coverage": view::coverage_from(state, node.span.as_ref().map(|span| span.file.as_str())),
        "bounds": {
            "truncated": truncated,
            "found": found,
            "shown": shown,
            "max_related": max_related,
            "sections": Value::Object(per_section),
            "reasons": reasons,
            "revision": state.snapshot().revision,
            "complete": !truncated && gaps.len() == 1,
            "runtime": false
        }
    });
    if let Some(object) = report.as_object_mut() {
        for section in sections {
            object.insert(section.name.to_owned(), Value::Array(section.shown));
        }
    }
    Ok(report)
}

/// Producers, models, tools, and knowledge this node depends on. Selector,
/// marker, and variable sites are listed once, under `variables`; `link:`
/// evidence repeats a bound edge that is already listed by its target node.
fn dependencies(domains: &[Value]) -> Vec<Value> {
    let mut rows: Vec<Value> = Vec::new();
    for item in domains {
        let relation = item["relation"].as_str().unwrap_or_default();
        let name = item["name"].as_str().unwrap_or_default();
        if !DEPENDENCY_RELATIONS.contains(&relation)
            || name.starts_with("link:")
            || is_variable_site(name)
        {
            continue;
        }
        let duplicate = rows
            .iter()
            .any(|row| row["id"] == item["id"] && row["relation"] == item["relation"]);
        if !duplicate {
            rows.push(item.clone());
        }
    }
    rows
}

fn variables(domains: &[Value]) -> Vec<Value> {
    domains
        .iter()
        .filter(|item| item["name"].as_str().is_some_and(is_variable_site))
        .cloned()
        .collect()
}

fn is_variable_site(name: &str) -> bool {
    VARIABLE_PREFIXES
        .iter()
        .any(|prefix| name.starts_with(prefix))
}

fn gaps(domains: &[Value]) -> Vec<String> {
    let mut gaps = vec!["runtime response shape is not provided".to_owned()];
    for item in domains {
        if let Some(name) = item["name"].as_str()
            && (name.starts_with("unresolved:")
                || name == "semantics:unsupported"
                || name == "semantics:structure_only")
        {
            gaps.push(name.to_owned());
        }
    }
    gaps.sort();
    gaps.dedup();
    gaps
}

/// The nodes an app contains, so a whole-app context is not empty.
fn members(state: &RepositoryState, app: &Node) -> Vec<Value> {
    let graph = state.graph();
    let mut nodes = graph
        .outgoing(&app.id)
        .filter(|edge| edge.kind == EdgeKind::Contains)
        .filter_map(|edge| graph.node(edge.target.as_str()))
        .filter(|node| node.kind.as_str() == "dify.node")
        .collect::<Vec<_>>();
    nodes.sort_by_key(|node| {
        node.span
            .as_ref()
            .map(|span| (span.start.line, span.start.column))
    });
    nodes.dedup_by(|left, right| left.id == right.id);
    nodes
        .into_iter()
        .map(|node| {
            json!({
                "id": node.id,
                "label": node.label,
                "kind": node.kind,
                "span": node.span
            })
        })
        .collect()
}
