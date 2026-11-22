use blazingly_json::{Map, Value, json};
use serde::Serialize;

mod definitions;
mod domain_specs;
mod profile;
mod prose;
mod schema;
mod validation;

pub use profile::ToolProfile;
pub(crate) use validation::{
    reject_undeclared_arguments, reject_unknown_arguments, require_valid_output_format,
};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDefinition {
    pub name: &'static str,
    pub description: &'static str,
    pub input_schema: Value,
}

#[must_use]
pub fn catalog() -> Vec<ToolDefinition> {
    definitions::SPECS
        .iter()
        .chain(domain_specs::DOMAIN_SPECS.iter())
        .filter(|spec| capability_is_compiled(spec.name))
        .map(|spec| tool(spec.name, spec.description, spec.required))
        .collect()
}

#[must_use]
pub fn catalog_for_profile(profile: ToolProfile) -> Vec<ToolDefinition> {
    catalog()
        .into_iter()
        .filter(|tool| profile.allows(tool.name))
        .collect()
}

/// The tool-specific arguments `tool` declares, required ones included, or
/// `None` for a name the catalog does not define.
fn declared_arguments(tool: &str) -> Option<Vec<&'static str>> {
    let spec = definitions::SPECS
        .iter()
        .chain(domain_specs::DOMAIN_SPECS.iter())
        .find(|spec| spec.name == tool)?;
    let mut keys = schema::optional_fields(tool).to_vec();
    keys.extend_from_slice(spec.required);
    Some(keys)
}

#[allow(clippy::needless_bool)]
fn capability_is_compiled(tool: &str) -> bool {
    if tool == "find_duplicates" {
        cfg!(feature = "clone")
    } else if matches!(
        tool,
        "change_impact"
            | "git_history"
            | "git_read_blob"
            | "cross_repo_git"
            | "verified_change"
            | "graph_diff"
            | "select_tests"
            | "perf_attribution"
    ) {
        cfg!(feature = "git")
    } else if tool == "search_code" {
        cfg!(feature = "search")
    } else if tool == "semantic_link" {
        cfg!(feature = "semantic")
    } else {
        true
    }
}

fn tool(
    tool_name: &'static str,
    description: &'static str,
    required: &[&'static str],
) -> ToolDefinition {
    let mut properties = Map::from_iter([
        (
            "output_format".to_owned(),
            json!({
                "type": "string",
                "enum": ["text", "json", "structured"],
                "default": "json",
                "description": "Controls MCP representation, not summary length: text returns a JSON-encoded text block; json returns \
                                structured output and mirrors it into text for clients that \
                                read only content; structured drops that mirror, which is the \
                                larger copy, and is safe only where the client reads \
                                structuredContent"
            }),
        ),
        (
            "expected_repository".to_owned(),
            json!({
                "type": "string",
                "description": "Path or folder name of the repository this call is about; \
                                the call fails instead of answering when the active \
                                repository differs. Every answer also carries a \
                                repository_context block naming its root, revision and \
                                graph age."
            }),
        ),
        (
            "repository".to_owned(),
            json!({
                "type": "string",
                "description": "Child directory inside the launch root. The call reads that graph and leaves the process pin unchanged. A relative path is joined to the launch root. An absolute path outside that root is refused"
            }),
        ),
        (
            "agent".to_owned(),
            json!({
                "type": "string",
                "description": "Caller name stored on this call in list_known_repos recent_requests. Omitted calls are stored as unset"
            }),
        ),
    ]);
    for name in schema::optional_fields(tool_name) {
        properties.insert((*name).to_owned(), schema::field_schema(tool_name, name));
    }
    for name in required {
        let schema = schema::field_schema(tool_name, name);
        properties.insert((*name).to_owned(), schema);
    }
    let required = required
        .iter()
        .map(|value| json!(value))
        .collect::<Vec<_>>();
    ToolDefinition {
        name: tool_name,
        description,
        input_schema: json!({
            "type": "object",
            "additionalProperties": false,
            "properties": properties,
            "required": required
        }),
    }
}
