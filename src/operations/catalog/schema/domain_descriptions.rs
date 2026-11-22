//! Field descriptions of the workflow, agent, diagram, and contract domain tools.

use blazingly_json::{Value, json};

pub(super) fn domain_field(tool: &str, name: &str) -> Option<Value> {
    match (tool, name) {
        ("n8n_inventory", "path") => Some(json!({
            "type": "string",
            "description": "Repository-relative workflow file or path fragment; omit to list every recognized export"
        })),
        ("n8n_trace", "cursor") => Some(json!({
            "type": "string",
            "description": "Opaque page token from a previous n8n_trace page.next_cursor; format v1:<offset>"
        })),
        ("web3_context" | "web3_impact", "task") => Some(json!({
            "type": "string",
            "description": "What the caller intends to change or inspect; used only to keep the bounded context on that question"
        })),
        ("dify_inventory", "path") => Some(json!({
            "type": "string",
            "description": "Repository-relative Dify YAML file or path fragment; omit to list every recognized export"
        })),
        ("agent_inventory", "path") => Some(json!({
            "type": "string",
            "description": "Repository-relative plugin, skill, or MCP config path fragment; omit to list every recognized package file"
        })),
        ("agent_change_impact", "before") => Some(json!({
            "type": "string",
            "description": "Repository-relative catalog snapshot used as the previous contract. A missing file matches no tools: changes stays empty and found is 0"
        })),
        ("agent_change_impact", "after") => Some(json!({
            "type": "string",
            "description": "Repository-relative catalog snapshot used as the current contract. A missing file matches no tools: changes stays empty and found is 0"
        })),
        ("dify_trace", "cursor") => Some(json!({
            "type": "string",
            "description": "Opaque page token from a previous dify_trace page.next_cursor; format v1:<offset>"
        })),
        ("diagram_inventory", "path") => Some(json!({
            "type": "string",
            "description": "Repository-relative Mermaid file, Markdown fence, or path fragment"
        })),
        ("diagram_trace", "cursor") => Some(json!({
            "type": "string",
            "description": "Opaque page token from a previous diagram_trace page.next_cursor; format v1:<offset>"
        })),
        ("web3_inventory", "path") => Some(json!({
            "type": "string",
            "description": "Repository-relative ABI, artifact, or consumer path fragment"
        })),
        ("web3_trace", "cursor") => Some(json!({
            "type": "string",
            "description": "Opaque page token from a previous web3_trace page.next_cursor; format v1:<offset>"
        })),
        ("web3_impact", "baseline") => Some(json!({
            "type": "string",
            "description": "Repository-relative previous ABI or artifact path. A missing file returns kind missing_input, not an empty ABI and not MEMBER_REMOVED"
        })),
        ("web3_impact", "candidate") => Some(json!({
            "type": "string",
            "description": "Repository-relative new ABI or artifact path. A missing file returns kind missing_input. provider is an alias of this field"
        })),
        ("web3_impact", "provider") => Some(json!({
            "type": "string",
            "description": "Alias for candidate when comparing a new contract interface"
        })),
        ("query_graph", "intent") => Some(json!({
            "type": "string",
            "enum": ["callers", "callees", "imports"],
            "description": "Walk direction when flow_direction is omitted: callers walks incoming edges, callees and imports walk outgoing edges. It overrides the intent a question implies and is echoed as intent"
        })),
        ("context_bundle", "intent") => Some(json!({
            "type": "string",
            "enum": ["callers", "callees", "imports", "types", "why"],
            "description": "Walk and context quota bias. Question text can also set this; exact seeds stay exact"
        })),
        _ => None,
    }
}
