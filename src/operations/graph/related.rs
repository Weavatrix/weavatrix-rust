use crate::engine::RepositoryState;
use std::collections::BTreeSet;
use weavatrix_graph::{Edge, NodeIndex};

#[derive(Clone, Copy, Eq, PartialEq)]
enum Bucket {
    Caller,
    Callee,
    Contract,
    Import,
    Test,
    Other,
}

pub(crate) struct RelatedPick {
    pub edge: Edge,
    pub other_id: String,
    pub category: &'static str,
}

pub fn pick_related(
    state: &RepositoryState,
    index: NodeIndex,
    subject: &str,
    max: usize,
    intent: Option<&str>,
) -> Vec<RelatedPick> {
    let mut used = BTreeSet::new();
    let mut picks = Vec::new();
    let quotas = quotas(intent, max);
    for (bucket, quota) in quotas {
        let mut taken = 0_usize;
        for edge in state
            .graph()
            .incoming_at(index)
            .chain(state.graph().outgoing_at(index))
        {
            if taken >= quota || picks.len() >= max {
                break;
            }
            let other = if edge.source.as_str() == subject {
                edge.target.as_str()
            } else {
                edge.source.as_str()
            };
            if other == subject
                || classify(state, edge, subject) != bucket
                || state
                    .graph()
                    .node(other)
                    .is_none_or(|node| node.span.is_none())
                || !used.insert(other.to_owned())
            {
                continue;
            }
            picks.push(RelatedPick {
                edge: edge.clone(),
                other_id: other.to_owned(),
                category: category_name(bucket),
            });
            taken += 1;
        }
    }
    picks
}

fn quotas(intent: Option<&str>, max: usize) -> [(Bucket, usize); 6] {
    let mut quotas = [
        (Bucket::Caller, 2),
        (Bucket::Callee, 2),
        (Bucket::Contract, 1),
        (Bucket::Import, 1),
        (Bucket::Test, 1),
        (Bucket::Other, max),
    ];
    let priority = match intent {
        Some("callers") => Some(0),
        Some("callees") => Some(1),
        Some("types") => Some(2),
        Some("imports") => Some(3),
        _ => None,
    };
    if let Some(priority) = priority {
        quotas[priority].1 = max / 2 + 1;
        quotas[..=priority].rotate_right(1);
    }
    quotas
}

fn classify(state: &RepositoryState, edge: &Edge, subject: &str) -> Bucket {
    let kind = edge.kind.as_str();
    let incoming = edge.target.as_str() == subject;
    if kind == "calls" || kind == "references" {
        return if incoming {
            Bucket::Caller
        } else {
            Bucket::Callee
        };
    }
    if matches!(
        kind,
        "implements" | "inherits" | "binds_input" | "uses_model"
    ) {
        return Bucket::Contract;
    }
    if kind == "imports" {
        return Bucket::Import;
    }
    let other = if incoming {
        edge.source.as_str()
    } else {
        edge.target.as_str()
    };
    if state.graph().node(other).is_some_and(is_test_node) {
        Bucket::Test
    } else {
        Bucket::Other
    }
}

fn is_test_node(node: &weavatrix_graph::Node) -> bool {
    node.kind.as_str() == "test"
        || node
            .span
            .as_ref()
            .is_some_and(|span| span.file.contains("test") || span.file.contains("spec"))
}

fn category_name(bucket: Bucket) -> &'static str {
    match bucket {
        Bucket::Caller => "caller",
        Bucket::Callee => "callee",
        Bucket::Contract => "contract",
        Bucket::Import => "import",
        Bucket::Test => "test",
        Bucket::Other => "other",
    }
}
