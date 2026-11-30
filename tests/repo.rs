#![allow(dead_code)]

#[path = "language_fixture/mod.rs"]
mod language_fixture;
#[path = "mermaid_support/mod.rs"]
mod mermaid_support;
#[path = "support/mod.rs"]
mod support;
#[path = "tool_fixture/mod.rs"]
mod tool_fixture;
#[path = "web3_support/mod.rs"]
mod web3_support;

#[path = "repo/api_contract_gaps/mod.rs"]
mod api_contract_gaps;
#[path = "repo/scan/clone_scope.rs"]
mod clone_scope;
#[path = "repo/dead_code_review.rs"]
mod dead_code_review;
#[path = "repo/duplicate_evidence.rs"]
mod duplicate_evidence;
#[path = "repo/duplicate_visibility.rs"]
mod duplicate_visibility;
#[path = "repo/git_fetch.rs"]
mod git_fetch;
#[path = "repo/git_graph_diff.rs"]
mod git_graph_diff;
#[path = "repo/git_graph_diff_detail.rs"]
mod git_graph_diff_detail;
#[path = "repo/git_read_blob.rs"]
mod git_read_blob;
#[path = "repo/health_cycles.rs"]
mod health_cycles;
#[path = "repo/health_nested_cargo.rs"]
mod health_nested_cargo;
#[path = "repo/line_shift/snapshot_identity.rs"]
mod line_shift_identity;
#[path = "repo/mermaid_flowcharts.rs"]
mod mermaid_flowcharts;
#[path = "repo/scan/scan_policy.rs"]
mod scan_policy;
#[path = "repo/slice_b/mod.rs"]
mod slice_b;
#[path = "repo/web3/call_sites.rs"]
mod web3_call_sites;
#[path = "repo/web3/consumers.rs"]
mod web3_consumers;
#[path = "repo/web3/integration.rs"]
mod web3_integration;
#[path = "repo/web3/trace.rs"]
mod web3_trace;
#[path = "repo/scan/worktree_line_endings.rs"]
mod worktree_line_endings;
