mod unused;

use super::entry_points::entry_points;
use super::paths::{path_is_in_scope, requested_path_scope};
use crate::engine::RepositoryState;
use crate::operations::{optional_bool, optional_u64};
use blazingly_json::{Value, json};
use std::collections::{BTreeSet, VecDeque};
use weavatrix_graph::{EdgeKind, GraphView, NodeIndex, NodeKind};

/// Entry points listed beside their count; the full set is often hundreds of
/// test and bench files that say nothing about the candidates.
const ENTRY_POINT_SAMPLE: usize = 10;

/// Why one node is a review candidate.
struct Finding {
    confidence: &'static str,
    score: u64,
    reason: &'static str,
}

pub(in crate::operations) fn dead_code(
    state: &RepositoryState,
    args: &Value,
) -> Result<Value, String> {
    let top = usize::try_from(optional_u64(args, "top_n")?.unwrap_or(30))
        .map_err(|_| "top_n is too large".to_owned())?;
    let min_confidence = optional_u64(args, "min_confidence")?.unwrap_or(0);
    if min_confidence > 100 {
        return Err("min_confidence must be between 0 and 100".to_owned());
    }
    let kinds = requested_kinds(args)?;
    let path_scope = requested_path_scope(args)?;
    let _ = optional_bool(args, "include_tests")?;
    let _ = optional_bool(args, "include_classified")?;
    let entries = entry_points(state);
    let reachable = reachable_from(state, &entries);
    let entry_nodes = entries
        .iter()
        .filter_map(|index| state.graph().node_at(*index))
        .collect::<Vec<_>>();
    let review = unused::Review::new(state, &entry_nodes);
    let mut candidates = state
        .graph()
        .nodes()
        .iter()
        .enumerate()
        .filter(|(_, node)| {
            matches!(
                node.kind,
                NodeKind::File
                    | NodeKind::Function
                    | NodeKind::Method
                    | NodeKind::Struct
                    | NodeKind::Enum
                    | NodeKind::Trait
            )
        })
        .filter(|(_, node)| {
            kinds
                .as_ref()
                .is_none_or(|requested| requested.contains(node.kind.as_str()))
        })
        .filter(|(_, node)| {
            path_is_in_scope(
                crate::operations::node_path(node).unwrap_or_default(),
                path_scope.as_deref(),
            )
        })
        .filter(|(slot, _)| crate::operations::node_is_visible(state, *slot, args))
        .filter(|(_, node)| !is_packaging_manifest_noise(node))
        .filter_map(|(slot, node)| {
            let index = NodeIndex::new(u32::try_from(slot).unwrap_or(u32::MAX));
            let finding = if reachable.contains(&index) {
                review.unused_function(index, node)?
            } else {
                unreachable(state, index, node)?
            };
            (finding.score >= min_confidence).then_some((node, finding))
        })
        .collect::<Vec<_>>();
    // Strongest evidence first, so `top_n` cuts the weakest tier.
    candidates.sort_by(|(left, left_finding), (right, right_finding)| {
        right_finding
            .score
            .cmp(&left_finding.score)
            .then_with(|| left.id.cmp(&right.id))
    });
    let total = candidates.len();
    let candidates = candidates
        .into_iter()
        .take(top)
        .map(|(node, finding)| {
            json!({
                "node": crate::operations::graph::compact_node(node),
                "confidence": finding.confidence,
                "confidence_score": finding.score,
                "reason": finding.reason,
                "caveat": "framework, reflection, public API, runtime and generated use may be invisible"
            })
        })
        .collect::<Vec<_>>();
    let sample = entry_nodes
        .iter()
        .filter(|node| path_is_in_scope(&node.label, path_scope.as_deref()))
        .map(|node| node.id.as_str())
        .take(ENTRY_POINT_SAMPLE)
        .collect::<Vec<_>>();
    Ok(json!({
        "candidates": candidates,
        "total_candidates": total,
        "entry_point_count": entries.len(),
        "entry_points": sample,
        "reachable_nodes": reachable.len(),
        "verdict": "REVIEW_ONLY"
    }))
}

/// A node no entry point reaches, when nothing else points at it either.
fn unreachable(
    state: &RepositoryState,
    index: NodeIndex,
    node: &weavatrix_graph::Node,
) -> Option<Finding> {
    let referenced = state
        .graph()
        .incoming_at(index)
        .any(|edge| edge.kind != EdgeKind::Contains && !type_only_import(edge));
    if referenced {
        return None;
    }
    let (confidence, score) = confidence(node);
    Some(Finding {
        confidence,
        score,
        reason: "unreachable from any declared entry point and no incoming call/import/reference evidence",
    })
}

fn requested_kinds(args: &Value) -> Result<Option<BTreeSet<String>>, String> {
    let Some(value) = args.get("kinds") else {
        return Ok(None);
    };
    let Some(items) = value.as_array() else {
        return Err("kinds must be an array of node-kind strings".to_owned());
    };
    let mut kinds = BTreeSet::new();
    for item in items {
        let Some(kind) = item.as_str() else {
            return Err("kinds must be an array of node-kind strings".to_owned());
        };
        kinds.insert(kind.to_ascii_lowercase());
    }
    Ok(Some(kinds))
}

/// Plugin packaging manifests and directories are inventory, not reviewable code.
fn is_packaging_manifest_noise(node: &weavatrix_graph::Node) -> bool {
    let Some(path) = crate::operations::node_path(node) else {
        return false;
    };
    let path = path.replace('\\', "/");
    let file_name = path.rsplit('/').next().unwrap_or(path.as_str());
    if matches!(file_name, "plugin.json" | "marketplace.json") || path == "server.json" {
        return true;
    }
    node.kind == NodeKind::File
        && path.split('/').any(|segment| {
            matches!(
                segment,
                ".cursor-plugin" | ".claude-plugin" | ".agents" | ".grok-plugin"
            )
        })
}

/// Evidence-tiered confidence on a real 0-100 scale: 25 for whole files
/// (entry conventions are incomplete), 50 for exported symbols (external
/// consumers are invisible), 85 for private symbols nothing references (the
/// strongest claim bounded static analysis can make; reflection and dynamic
/// dispatch keep it below 100).
fn confidence(node: &weavatrix_graph::Node) -> (&'static str, u64) {
    if node.kind == NodeKind::File {
        return ("low", 25);
    }
    if flag(node, "exported") {
        ("medium", 50)
    } else {
        ("high", 85)
    }
}

fn flag(node: &weavatrix_graph::Node, name: &str) -> bool {
    matches!(
        node.attributes.get(name),
        Some(weavatrix_graph::AttributeValue::Bool(true))
    )
}

/// Everything a declared entry point can reach through runtime graph edges.
fn reachable_from(state: &RepositoryState, entries: &[NodeIndex]) -> BTreeSet<NodeIndex> {
    let mut seen = entries.iter().copied().collect::<BTreeSet<_>>();
    let mut queue = entries.iter().copied().collect::<VecDeque<_>>();
    while let Some(index) = queue.pop_front() {
        for edge_index in state.graph().outgoing_edges(index) {
            let Some(edge) = state.graph().edge_at(edge_index) else {
                continue;
            };
            if !keeps_target_live(edge) {
                continue;
            }
            let Some(endpoints) = state.graph().edge_endpoints(edge_index) else {
                continue;
            };
            if seen.insert(endpoints.target()) {
                queue.push_back(endpoints.target());
            }
        }
    }
    seen
}

/// A type-only import is a name binding, not a runtime use.
fn type_only_import(edge: &weavatrix_graph::Edge) -> bool {
    edge.kind == EdgeKind::Imports
        && matches!(
            edge.attributes.get("coupling"),
            Some(weavatrix_graph::AttributeValue::String(value)) if value == "type-only"
        )
}

fn keeps_target_live(edge: &weavatrix_graph::Edge) -> bool {
    if type_only_import(edge) {
        return false;
    }
    matches!(
        edge.kind,
        EdgeKind::Contains | EdgeKind::Imports | EdgeKind::ReExports | EdgeKind::Calls
    )
}

#[cfg(test)]
mod tests {
    use super::{keeps_target_live, type_only_import};
    use weavatrix_graph::{Confidence, Edge, EdgeKind, EvidenceKind, NodeId, Provenance};

    #[test]
    fn a_type_only_import_does_not_count_as_a_use() {
        let provenance = Provenance::new("test", EvidenceKind::Parsed, Confidence::High).unwrap();
        let typed = Edge::new(
            NodeId::new("file:a.ts").unwrap(),
            NodeId::new("file:b.ts").unwrap(),
            EdgeKind::Imports,
            provenance.clone(),
        )
        .with_attribute("coupling", "type-only");
        let runtime = Edge::new(
            NodeId::new("file:a.ts").unwrap(),
            NodeId::new("file:b.ts").unwrap(),
            EdgeKind::Imports,
            provenance,
        )
        .with_attribute("coupling", "runtime");
        assert!(type_only_import(&typed));
        assert!(!type_only_import(&runtime));
        assert!(!keeps_target_live(&typed));
        assert!(keeps_target_live(&runtime));
    }
}
