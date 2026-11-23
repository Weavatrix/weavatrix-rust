//! Reference join points such as n8n `workflow_id:wf-1`. A caller points at
//! the reference with `calls_workflow` or `handles_error_with`; the export that
//! declares the id points at the same node with `configures`. Resolving the
//! pair turns the placeholder into the real workflow, and a reference no export
//! provides stays visible as not provided.

use super::graph::Hop;
use crate::engine::RepositoryState;
use std::collections::{BTreeMap, BTreeSet};
use weavatrix_graph::{EdgeKind, Node, NodeId};

/// `ref_kind` names the join nodes; `entry` is the label of the domain that
/// marks a provider's entry node (`entry:executeWorkflow` for n8n).
#[derive(Clone, Copy)]
pub(in crate::operations) struct Join<'a> {
    pub ref_kind: &'a str,
    pub entry: &'a str,
}

/// Where a hop into a reference lands, with the detail that says why.
pub(super) struct Landing {
    pub to: String,
    pub detail: String,
}

/// Every reference node of `join.ref_kind`, mapped to its landings: the
/// provider's entry node when it has exactly one, else the provider itself.
pub(super) fn landings(
    state: &RepositoryState,
    join: Join<'_>,
    owners: &BTreeSet<String>,
) -> BTreeMap<String, Vec<Landing>> {
    let mut out = BTreeMap::<String, Vec<Landing>>::new();
    for node in state
        .graph()
        .nodes()
        .iter()
        .filter(|node| node.kind.as_str() == join.ref_kind)
    {
        let landings = providers(state, node, owners)
            .into_iter()
            .map(|provider| Landing {
                to: entry_of(state, provider, join.entry)
                    .unwrap_or(provider)
                    .id
                    .as_str()
                    .to_owned(),
                detail: format!("{}: provided by {}", node.label, provider.label),
            })
            .collect::<Vec<_>>();
        out.insert(node.id.as_str().to_owned(), landings);
    }
    out
}

/// The owner-kind nodes that declare `reference` through `configures`.
pub(in crate::operations) fn providers<'a>(
    state: &'a RepositoryState,
    reference: &Node,
    owners: &BTreeSet<String>,
) -> Vec<&'a Node> {
    state
        .graph()
        .incoming(&reference.id)
        .filter(|edge| edge.kind == EdgeKind::Configures)
        .filter_map(|edge| state.graph().node(edge.source.as_str()))
        .filter(|source| owners.contains(source.kind.as_str()))
        .collect()
}

fn entry_of<'a>(state: &'a RepositoryState, provider: &Node, entry: &str) -> Option<&'a Node> {
    let entries = state
        .graph()
        .outgoing(&provider.id)
        .filter(|edge| edge.kind == EdgeKind::Contains)
        .filter_map(|edge| state.graph().node(edge.target.as_str()))
        .filter(|child| has_domain(state, &child.id, entry))
        .collect::<Vec<_>>();
    match entries.as_slice() {
        [one] => Some(one),
        _ => None,
    }
}

fn has_domain(state: &RepositoryState, owner: &NodeId, label: &str) -> bool {
    state
        .graph()
        .outgoing(owner)
        .filter_map(|edge| state.graph().node(edge.target.as_str()))
        .any(|target| target.label == label)
}

/// A hop into a reference node lands on what provides it; a reference that
/// nothing provides keeps its placeholder and says so.
pub(super) fn joined(
    hop: Hop,
    declares: bool,
    landings: Option<&BTreeMap<String, Vec<Landing>>>,
) -> Vec<Hop> {
    let Some(targets) = landings.and_then(|map| map.get(&hop.to)) else {
        return vec![hop];
    };
    if declares {
        return vec![hop];
    }
    if targets.is_empty() {
        return vec![Hop {
            detail: "reference is not provided by any export in this repository".to_owned(),
            ..hop
        }];
    }
    targets
        .iter()
        .map(|landing| Hop {
            from: hop.from.clone(),
            to: landing.to.clone(),
            relation: hop.relation.clone(),
            detail: landing.detail.clone(),
        })
        .collect()
}
