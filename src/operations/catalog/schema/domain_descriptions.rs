//! Field descriptions of the workflow, agent, diagram, and contract domain tools.

use blazingly_json::{Value, json};

pub(super) fn domain_field(tool: &str, name: &str) -> Option<Value> {
    match (tool, name) {
        ("n8n_inventory", "path") => Some(json!({
            "type": "string",
            "description": "Repository-relative workflow file or path fragment; omit to list every recognized export"
        })),
        ("n8n_trace" | "dify_trace" | "diagram_trace" | "web3_trace", "cursor") => Some(json!({
            "type": "string",
            "description": "page.next_cursor (v1:<offset>)"
        })),
        ("web3_trace", "depth") => Some(json!({
            "type": "integer",
            "minimum": 1,
            "maximum": 32,
            "default": 8,
            "description": "Most edges to walk from the label (default 8); a step's hop is its fewest edges"
        })),
        ("web3_trace", "max_nodes") => Some(json!({
            "type": "integer",
            "minimum": 1,
            "maximum": 500,
            "default": 64,
            "description": "Steps and call_sites per page (default 64)"
        })),
        ("n8n_context" | "dify_context", "task") => Some(json!({
            "type": "string",
            "description": "Caller goal; echoed back, consumers are listed for every goal"
        })),
        ("web3_context" | "web3_impact", "task") => Some(json!({
            "type": "string",
            "description": "Caller goal; only focuses the bound"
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
            "description": "Repository-relative previous catalog snapshot"
        })),
        ("agent_change_impact", "after") => Some(json!({
            "type": "string",
            "description": "Repository-relative current catalog snapshot"
        })),
        ("diagram_inventory", "path") => Some(json!({
            "type": "string",
            "description": "Repository-relative Mermaid file, Markdown fence, or path fragment"
        })),
        ("web3_inventory", "path") => Some(json!({
            "type": "string",
            "description": "Repository-relative ABI, artifact, or consumer path fragment"
        })),
        ("web3_impact", "baseline") => Some(json!({
            "type": "string",
            "description": "Repository-relative previous ABI or artifact"
        })),
        ("web3_impact", "candidate") => Some(json!({
            "type": "string",
            "description": "Repository-relative new ABI or artifact; provider is an alias"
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
