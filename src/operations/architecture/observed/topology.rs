//! Service topology, gaps, and weak spots for a repository set.

use blazingly_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const MARKS: &[&str] = &[
    "gateway",
    "event_bus",
    "pub_sub",
    "message_queue",
    "outbox",
    "saga",
];

pub(super) struct Topology {
    pub(super) style: Option<&'static str>,
    pub(super) status: &'static str,
    pub(super) basis: &'static str,
}

pub(super) fn classify(nodes: &[Value], links: &[Value]) -> Topology {
    if cyclic(links) {
        return Topology {
            style: Some("mesh"),
            status: "CANDIDATE",
            basis: "services call each other in a cycle",
        };
    }
    if let Some(topology) = gateway(nodes, links) {
        return topology;
    }
    if choreography(nodes) {
        return Topology {
            style: Some("choreography"),
            status: "CANDIDATE",
            basis: "a service uses events or a queue",
        };
    }
    if orchestrated(nodes, links) {
        return Topology {
            style: Some("orchestration"),
            status: "CANDIDATE",
            basis: "one service calls the others",
        };
    }
    if links.is_empty() {
        return Topology {
            style: Some("independent"),
            status: "INSUFFICIENT_EVIDENCE",
            basis: "no package link joins these repositories",
        };
    }
    Topology {
        style: None,
        status: "CANDIDATE",
        basis: "package links do not form a named service topology",
    }
}

fn gateway(nodes: &[Value], links: &[Value]) -> Option<Topology> {
    if links.is_empty() {
        return None;
    }
    let hubs = nodes
        .iter()
        .filter(|node| hub(node))
        .filter_map(|node| node.get("name").and_then(Value::as_str))
        .collect::<Vec<_>>();
    if hubs.is_empty() || !star(&hubs, links) {
        return None;
    }
    let named = hubs.iter().filter(|name| gateway_name(name)).count();
    let covered = nodes.iter().all(|node| {
        let Some(name) = node.get("name").and_then(Value::as_str) else {
            return false;
        };
        hubs.contains(&name)
            || links
                .iter()
                .any(|link| link["from"] == name || link["to"] == name)
    });
    if named == 1 && hubs.len() == 1 && covered {
        Some(Topology {
            style: Some("gateway"),
            status: "SUPPORTED",
            basis: "other services connect only through the gateway",
        })
    } else {
        Some(Topology {
            style: Some("gateway"),
            status: "CANDIDATE",
            basis: "service links form a hub",
        })
    }
}

fn star(hubs: &[&str], links: &[Value]) -> bool {
    links.iter().all(|link| {
        let from = link.get("from").and_then(Value::as_str).unwrap_or("");
        let to = link.get("to").and_then(Value::as_str).unwrap_or("");
        hubs.contains(&from) || hubs.contains(&to)
    })
}

fn hub(node: &Value) -> bool {
    node.get("name")
        .and_then(Value::as_str)
        .is_some_and(gateway_name)
        || marked(node, "gateway")
}

fn gateway_name(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "gateway" | "bff" | "edge" | "proxy"
    )
}

fn marked(node: &Value, name: &str) -> bool {
    node.get("patterns")
        .and_then(Value::as_array)
        .is_some_and(|items| items.iter().any(|item| item == name))
}

fn choreography(nodes: &[Value]) -> bool {
    nodes
        .iter()
        .any(|node| MARKS.iter().skip(1).any(|name| marked(node, name)))
}

fn orchestrated(nodes: &[Value], links: &[Value]) -> bool {
    let mut outs = BTreeMap::<&str, usize>::new();
    for node in nodes {
        if let Some(name) = node.get("name").and_then(Value::as_str) {
            outs.insert(name, 0);
        }
    }
    for link in links {
        if let Some(from) = link.get("from").and_then(Value::as_str)
            && let Some(count) = outs.get_mut(from)
        {
            *count += 1;
        }
    }
    let wide = outs.values().filter(|count| **count >= 2).count();
    let quiet = outs.values().filter(|count| **count == 0).count();
    wide == 1 && quiet + 1 == outs.len() && outs.len() >= 2
}

fn cyclic(links: &[Value]) -> bool {
    let mut reach = BTreeSet::<(&str, &str)>::new();
    for link in links {
        let Some(from) = link.get("from").and_then(Value::as_str) else {
            continue;
        };
        let Some(to) = link.get("to").and_then(Value::as_str) else {
            continue;
        };
        if from == to {
            return true;
        }
        reach.insert((from, to));
    }
    if reach.iter().any(|(from, to)| reach.contains(&(*to, *from))) {
        return true;
    }
    for _ in 0..8 {
        let snapshot = reach.clone();
        let mut grew = false;
        for (start, middle) in &snapshot {
            for (from, end) in &snapshot {
                if middle == from && reach.insert((*start, *end)) {
                    grew = true;
                    if start == end || reach.contains(&(*end, *start)) {
                        return true;
                    }
                }
            }
        }
        if !grew {
            break;
        }
    }
    false
}

pub(super) fn service_gaps(nodes: &[Value], links: &[Value], topology: &Topology) -> Vec<Value> {
    let mut rows = Vec::new();
    if links.is_empty() && nodes.len() >= 2 {
        rows.push(gap(
            "no_service_link",
            "no package link joins these repositories",
            &[],
        ));
    }
    if topology.style == Some("mesh") {
        rows.push(gap(
            "service_cycle",
            "services call each other in a cycle",
            &[],
        ));
    }
    let alone = isolated(nodes, links);
    if !links.is_empty() && !alone.is_empty() {
        rows.push(gap(
            "isolated_service",
            "a service has no package link while others connect",
            &alone,
        ));
    }
    if choreography(nodes) && !durable(nodes) {
        rows.push(gap(
            "choreography_durability",
            "choreography has no outbox or saga",
            &[],
        ));
    }
    rows.truncate(6);
    rows
}

fn gap(name: &str, basis: &str, paths: &[String]) -> Value {
    let mut value = json!({"name": name, "status": "CANDIDATE", "basis": basis});
    if let Some(object) = value.as_object_mut() {
        object.insert("paths".to_owned(), json!(paths));
    }
    value
}

pub(super) fn weak_spots(nodes: &[Value], links: &[Value], topology: &Topology) -> Vec<String> {
    let mut rows = Vec::new();
    if !links.is_empty() {
        for name in isolated(nodes, links) {
            rows.push(format!("service {name} has no package link"));
        }
    }
    if topology.style == Some("mesh") && nodes.len() >= 3 && !nodes.iter().any(hub) {
        rows.push("three or more services call each other with no gateway".to_owned());
    }
    if choreography(nodes) && !durable(nodes) {
        rows.push("choreography has no outbox or saga".to_owned());
    }
    rows.truncate(6);
    rows
}

fn durable(nodes: &[Value]) -> bool {
    nodes
        .iter()
        .any(|node| marked(node, "outbox") || marked(node, "saga"))
}

fn isolated(nodes: &[Value], links: &[Value]) -> Vec<String> {
    nodes
        .iter()
        .filter_map(|node| {
            let name = node.get("name").and_then(Value::as_str)?;
            let touched = links
                .iter()
                .any(|link| link["from"] == name || link["to"] == name);
            (!touched).then(|| name.to_owned())
        })
        .collect()
}

pub(super) fn service_patterns(nodes: &[Value]) -> Value {
    let mut names = BTreeSet::new();
    for node in nodes {
        let Some(patterns) = node.get("patterns").and_then(Value::as_array) else {
            continue;
        };
        for pattern in patterns.iter().filter_map(Value::as_str) {
            if MARKS.contains(&pattern) {
                names.insert(pattern);
            }
        }
    }
    json!(names.into_iter().collect::<Vec<_>>())
}
