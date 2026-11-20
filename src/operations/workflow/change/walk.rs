use super::{radius, symbols};
use blazingly_json::Value;
use std::collections::BTreeSet;
use weavatrix_graph::Graph;

pub(super) fn walk_seeds(
    baseline: Option<&Graph>,
    candidate: &Graph,
    seeds: &[symbols::SymbolChange],
    base_rev: &str,
    head_rev: &str,
    depth: usize,
    max: usize,
) -> (Vec<Value>, Vec<Value>, bool) {
    let mut impacts = Vec::new();
    let mut witnesses = Vec::new();
    let mut seen = BTreeSet::new();
    let mut walk_partial = false;
    for seed in seeds.iter().filter(|item| item.change.walk()) {
        let graph = if seed.use_baseline {
            baseline
        } else {
            Some(candidate)
        };
        let Some(graph) = graph else {
            continue;
        };
        let Some(node) = graph.node(&seed.id) else {
            continue;
        };
        let revision = if seed.use_baseline {
            base_rev
        } else {
            head_rev
        };
        // Each seed may contribute up to max_nodes new nodes. The combined
        // set is trimmed once, so one file_scope symbol cannot spend the cap
        // before the others are seen.
        let (hits, capped) = radius::reverse_hits(
            graph,
            node,
            &radius::Walk {
                depth,
                max,
                revision,
                change: seed.change.as_str(),
                coarse: seed.coarse,
                already: &seen,
            },
        );
        walk_partial |= capped;
        absorb(&mut impacts, &mut witnesses, &mut seen, hits);
    }
    walk_partial |= prefer_within_cap(&mut impacts, &mut witnesses, max);
    (impacts, witnesses, walk_partial)
}

fn absorb(
    impacts: &mut Vec<Value>,
    witnesses: &mut Vec<Value>,
    seen: &mut BTreeSet<String>,
    hits: Vec<Value>,
) {
    for hit in hits {
        let Some(id) = hit["node"]["id"].as_str() else {
            continue;
        };
        if seen.insert(id.to_owned()) {
            impacts.push(hit["node"].clone());
            witnesses.push(hit);
        }
    }
}

/// Keeps at most `max` impacted nodes. Production nodes come before tests,
/// and a closer caller comes before a farther one.
fn prefer_within_cap(impacts: &mut Vec<Value>, witnesses: &mut Vec<Value>, max: usize) -> bool {
    if impacts.len() <= max {
        return false;
    }
    let mut order = witnesses.iter().enumerate().collect::<Vec<_>>();
    order.sort_by(|left, right| {
        impact_is_test(&left.1["node"])
            .cmp(&impact_is_test(&right.1["node"]))
            .then_with(|| json_distance(left.1).cmp(&json_distance(right.1)))
            .then_with(|| left.0.cmp(&right.0))
    });
    let mut keep = BTreeSet::new();
    for (_, hit) in order {
        let Some(id) = hit["node"]["id"].as_str() else {
            continue;
        };
        keep.insert(id.to_owned());
        if keep.len() == max {
            break;
        }
    }
    impacts.retain(|node| node["id"].as_str().is_some_and(|id| keep.contains(id)));
    witnesses.retain(|hit| {
        hit["node"]["id"]
            .as_str()
            .is_some_and(|id| keep.contains(id))
    });
    true
}

fn json_distance(hit: &Value) -> u64 {
    hit["distance"].as_u64().unwrap_or(u64::MAX)
}

fn impact_is_test(node: &Value) -> bool {
    let path = node
        .get("span")
        .and_then(|span| span.get("file"))
        .and_then(Value::as_str)
        .or_else(|| node.get("label").and_then(Value::as_str))
        .unwrap_or("");
    let path = path.replace('\\', "/");
    path.ends_with("_test.go")
        || path.ends_with("_test.rs")
        || path.ends_with("_test.py")
        || path
            .split('/')
            .any(|part| part == "test" || part == "tests")
}
