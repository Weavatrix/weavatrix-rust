use crate::engine::RepositoryState;
use crate::operations::domain_walk::{self, WalkSpec};
use blazingly_json::Value;

const TRACE_PAGE: u64 = 100;
const RELATIONS: &[&str] = &[
    "flows_to",
    "depends_on_output",
    "handles_error_with",
    "calls_workflow",
];

pub(super) fn trace(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    let request = domain_walk::parse_trace("n8n_trace", args, TRACE_PAGE)?;
    let revision = state.snapshot().revision.as_str();
    let offset = domain_walk::page_offset_for(args, revision)?;
    let incoming = domain_walk::incoming_arg(args)?;
    let start = match domain_walk::resolve_index(state, &request.label)? {
        Ok(index) => index,
        Err(empty) => return Ok(empty),
    };
    let start_id = state.node(start)?.id.clone();
    let mut report = domain_walk::trace(
        state,
        &WalkSpec {
            start: start_id.as_str(),
            depth: request.depth,
            max_nodes: request.max_nodes,
            offset,
            relations: RELATIONS,
            port_kind: "n8n.port",
            owner_kinds: &["n8n.node", "n8n.workflow"],
            incoming,
            revision,
            join: Some(domain_walk::Join {
                ref_kind: "n8n.workflow_ref",
                entry: "entry:executeWorkflow",
            }),
        },
    );
    if let Some(object) = report.as_object_mut() {
        object.insert("label".to_owned(), blazingly_json::json!(request.label));
    }
    Ok(report)
}
