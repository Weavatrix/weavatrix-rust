//! What every tool shares: the four envelope arguments its schema declares,
//! the `repository_context` block its answer carries, and the one place that
//! explains both at length.
//!
//! The schemas keep one short line per envelope argument because `tools/list`
//! repeats them for every tool. The full explanation is
//! [`server_instructions`], which a host sends once in the MCP `initialize`
//! result.

use crate::engine::{RepositoryState, display_root};
use blazingly_json::{Map, Value, json};

const SERVER_INSTRUCTIONS: &str = "\
Weavatrix answers read-only questions about one local repository from an indexed code graph. \
Inferred evidence is labelled as inferred.

Every tool accepts four envelope arguments:
- output_format (text, json or structured; default json) controls the MCP representation, not \
summary length. text returns a JSON-encoded text block. json returns structured output and mirrors \
it into text for clients that read only content. structured drops that mirror, which is the larger \
copy, and is safe only where the client reads structuredContent.
- expected_repository is the path or folder name of the repository the call is about. The call \
fails instead of answering when the active repository differs.
- repository is a child directory inside the launch root. The call reads that graph and leaves the \
process pin unchanged. A relative path is joined to the launch root. An absolute path outside that \
root is refused.
- agent is the caller name stored on this call in list_known_repos recent_requests. Omitted calls \
are stored as unset.

Every answer names its repository in repository_context. By default that block is root (printed \
with / separators) and head, the first 12 hex digits of the current Git HEAD (absent when no Git \
HEAD can be read). \
graph_stats, list_known_repos, open_repo, rebuild_graph, and any call with response_detail full \
carry the full block: root, git_head, graph_age_seconds, and scan_revision. scan_revision is left \
out where the answer already prints the same hash as revision, as graph_stats does. run_audit and \
trace_api_contract always carry scan_revision, the value that revision-bound test and runtime \
evidence must name as repositoryRevision.

token_budget, on the tools that offer it, is an approximate output ceiling in tokens (serialized \
bytes / 4). Result arrays are trimmed from the tail to fit, and the token_budget receipt in the \
answer states what was dropped.";

/// Server-level instructions for the MCP `initialize` result.
///
/// The per-tool schemas describe the envelope arguments in one line each;
/// this text carries their full meaning and the `repository_context`
/// contract, so a host sends it once instead of in every tool schema.
#[must_use]
pub fn server_instructions() -> &'static str {
    SERVER_INSTRUCTIONS
}

/// The envelope arguments every tool schema declares.
pub(super) fn properties() -> Map<String, Value> {
    Map::from_iter([
        (
            "output_format".to_owned(),
            json!({
                "type": "string",
                "enum": ["text", "json", "structured"],
                "default": "json",
                "description": "structured: no text mirror"
            }),
        ),
        (
            "expected_repository".to_owned(),
            json!({
                "type": "string",
                "description": "Fail if another repo is active"
            }),
        ),
        (
            "repository".to_owned(),
            json!({
                "type": "string",
                "description": "Child repo dir to read"
            }),
        ),
        (
            "agent".to_owned(),
            json!({
                "type": "string",
                "description": "Caller name to log"
            }),
        ),
    ])
}

/// Answers that print the full block by default: the repository-identity
/// tools, where the revision and graph age are the point of the call.
const FULL_CONTEXT: &[&str] = &[
    "graph_stats",
    "list_known_repos",
    "open_repo",
    "rebuild_graph",
];

/// Answers whose callers key evidence by the scan revision: `run_audit` test
/// evidence and `trace_api_contract` runtime evidence name it as
/// `repositoryRevision`.
const REVISION_KEYED: &[&str] = &["run_audit", "trace_api_contract"];

fn full_detail(tool: &str, args: &Value) -> bool {
    FULL_CONTEXT.contains(&tool)
        || args.get("response_detail").and_then(Value::as_str) == Some("full")
}

/// The `repository_context` block for one call, before the answer exists.
///
/// The default names the root and an abbreviated Git HEAD. The full block
/// adds the scan revision, the whole HEAD and the graph age.
pub(crate) fn repository_context(state: &RepositoryState, tool: &str, args: &Value) -> Value {
    let root = display_root(state.root());
    let head = crate::engine::git_head(state.root());
    if full_detail(tool, args) {
        return json!({
            "root": root,
            "scan_revision": state.snapshot().revision,
            "git_head": head,
            "graph_age_seconds": state.graph_age_seconds()
        });
    }
    let mut context = Map::from_iter([("root".to_owned(), json!(root))]);
    if let Some(head) = head {
        let short = head.get(..12).unwrap_or(&head);
        context.insert("head".to_owned(), json!(short));
    }
    if REVISION_KEYED.contains(&tool) {
        context.insert("scan_revision".to_owned(), json!(state.snapshot().revision));
    }
    Value::Object(context)
}

/// Attaches `repository_context` to a finished answer. A scan revision the
/// answer already prints as its own `revision` is not repeated.
pub(crate) fn attach(state: &RepositoryState, tool: &str, args: &Value, report: &mut Value) {
    let mut context = repository_context(state, tool, args);
    let printed = report.get("revision").and_then(Value::as_str);
    if printed.is_some()
        && printed == context.get("scan_revision").and_then(Value::as_str)
        && let Some(context) = context.as_object_mut()
    {
        context.remove("scan_revision");
    }
    if let Some(object) = report.as_object_mut() {
        object.insert("repository_context".to_owned(), context);
    }
}
