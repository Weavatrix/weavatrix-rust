use blazingly_json::{Value, json};
use serde::Serialize;

mod definitions;
mod domain_specs;
mod envelope;
mod profile;
mod prose;
mod schema;
mod validation;

pub use envelope::server_instructions;
pub(crate) use envelope::{attach as attach_repository_context, repository_context};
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
    let mut properties = envelope::properties();
    for name in schema::optional_fields(tool_name) {
        // A tool that also lists an envelope argument keeps its one-line
        // envelope schema; server_instructions() explains it once.
        if properties.contains_key(*name) {
            continue;
        }
        properties.insert((*name).to_owned(), schema::field_schema(tool_name, name));
    }
    for name in required {
        let schema = schema::field_schema(tool_name, name);
        properties.insert((*name).to_owned(), schema);
    }
    let mut input_schema = json!({
        "type": "object",
        "additionalProperties": false,
        "properties": properties
    });
    // An absent `required` is the empty list; tools/list repeats it per tool.
    if !required.is_empty()
        && let Some(object) = input_schema.as_object_mut()
    {
        object.insert("required".to_owned(), json!(required));
    }
    ToolDefinition {
        name: tool_name,
        description,
        input_schema,
    }
}
