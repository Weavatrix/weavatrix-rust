//! Downstream consumers of one Dify node.
//!
//! Edge direction differs by relation. `flows_to` points from a node to its
//! successor, so the consumers are the *targets* of outgoing `flows_to`. Data
//! relations (`depends_on_output`, `reads_variable`, `binds_input`) point from
//! the reader to the producer, so the consumers are the *sources* of incoming
//! data edges. A node that writes a conversation variable is consumed by every
//! node that reads that variable.

use crate::engine::RepositoryState;
use blazingly_json::{Value, json};
use weavatrix_graph::{Node, NodeIndex};

const DATA_READS: &[&str] = &["depends_on_output", "reads_variable", "binds_input"];

struct Consumer<'a> {
    node: &'a Node,
    relations: Vec<String>,
    via: Vec<String>,
}

/// Every proved consumer of `index`, one row per consumer node.
pub(super) fn consumers(state: &RepositoryState, index: NodeIndex) -> Vec<Value> {
    let graph = state.graph();
    let Some(selected) = graph.node_at(index) else {
        return Vec::new();
    };
    let mut rows: Vec<Consumer<'_>> = Vec::new();
    for edge in graph.outgoing_at(index) {
        if edge.kind.as_str() == "flows_to" {
            add(
                &mut rows,
                graph.node(edge.target.as_str()),
                "flows_to",
                None,
            );
        }
    }
    for edge in graph.incoming_at(index) {
        if DATA_READS.contains(&edge.kind.as_str()) {
            add(
                &mut rows,
                graph.node(edge.source.as_str()),
                edge.kind.as_str(),
                None,
            );
        }
    }
    for written in graph.outgoing_at(index) {
        if written.kind.as_str() != "writes_variable" {
            continue;
        }
        let Some(variable) = graph.node(written.target.as_str()) else {
            continue;
        };
        for edge in graph.incoming(&variable.id) {
            if DATA_READS.contains(&edge.kind.as_str()) {
                add(
                    &mut rows,
                    graph.node(edge.source.as_str()),
                    edge.kind.as_str(),
                    Some(variable.label.as_str()),
                );
            }
        }
    }
    rows.sort_by(|left, right| left.node.span.cmp(&right.node.span));
    rows.into_iter()
        .filter(|row| row.node.id != selected.id)
        .map(|row| {
            let mut value = json!({
                "id": row.node.id,
                "label": row.node.label,
                "kind": row.node.kind,
                "relations": row.relations,
                "span": row.node.span
            });
            if !row.via.is_empty()
                && let Some(object) = value.as_object_mut()
            {
                object.insert("via".to_owned(), json!(row.via));
            }
            value
        })
        .collect()
}

fn add<'a>(
    rows: &mut Vec<Consumer<'a>>,
    node: Option<&'a Node>,
    relation: &str,
    via: Option<&str>,
) {
    // Port and `link:` evidence nodes hang off the same relations; only a
    // Dify node can consume another node's output.
    let Some(node) = node.filter(|node| node.kind.as_str() == "dify.node") else {
        return;
    };
    let position = rows.iter().position(|row| row.node.id == node.id);
    let row = if let Some(position) = position {
        &mut rows[position]
    } else {
        rows.push(Consumer {
            node,
            relations: Vec::new(),
            via: Vec::new(),
        });
        let last = rows.len() - 1;
        &mut rows[last]
    };
    if !row.relations.iter().any(|known| known == relation) {
        row.relations.push(relation.to_owned());
    }
    if let Some(via) = via
        && !row.via.iter().any(|known| known == via)
    {
        row.via.push(via.to_owned());
    }
}
