use super::super::coupling::coupling_relations;
use super::merge::{merge_units, ordered};
use crate::engine::RepositoryState;
use std::collections::{BTreeMap, BTreeSet};
use weavatrix_graph::{Node, NodeIndex, NodeKind};

pub(super) struct Projection {
    pub clusters: Vec<Cluster>,
    pub boundaries: Vec<Boundary>,
    /// Product files that share no coupling edge with any other product file.
    pub isolated: Vec<String>,
    pub resolution: u64,
    pub hub_degree: u64,
}

pub(super) struct Cluster {
    pub key: String,
    pub kind: &'static str,
    pub files: Vec<NodeIndex>,
    pub paths: Vec<String>,
}

pub(super) struct Boundary {
    pub from: String,
    pub to: String,
    pub from_key: String,
    pub to_key: String,
    pub relation: String,
    pub why: &'static str,
}

pub(super) struct Pair {
    pub left: String,
    pub right: String,
    pub left_dir: String,
    pub right_dir: String,
    relations: BTreeSet<String>,
}

pub(super) fn project(
    state: &RepositoryState,
    include_non_product: bool,
    resolution: u64,
    hub_degree: u64,
) -> Projection {
    let files = file_paths(state, include_non_product);
    let (pairs, dependents) = file_pairs(state, &files);
    let hubs = hub_files(&dependents, hub_degree);
    let coupled = pairs
        .iter()
        .flat_map(|pair| [pair.left.as_str(), pair.right.as_str()])
        .collect::<BTreeSet<_>>();
    let unit_keys = merge_units(&coupled, &pairs, &hubs, resolution);
    let isolated = files
        .keys()
        .filter(|path| !coupled.contains(path.as_str()))
        .cloned()
        .collect::<Vec<_>>();
    let clusters = cluster(&files, &hubs, &unit_keys, &coupled);
    let keys = file_keys(&clusters);
    Projection {
        clusters,
        boundaries: boundaries(&pairs, &hubs, &keys),
        isolated,
        resolution,
        hub_degree,
    }
}

fn file_paths(state: &RepositoryState, include_non_product: bool) -> BTreeMap<String, NodeIndex> {
    let scope = (!include_non_product).then(|| super::ProductScope::new(state));
    state
        .graph()
        .nodes()
        .iter()
        .enumerate()
        .filter_map(|(slot, node)| {
            if node.kind != NodeKind::File {
                return None;
            }
            if scope
                .as_ref()
                .is_some_and(|scope| scope.excludes_path(&node.label))
            {
                return None;
            }
            Some((
                node.label.clone(),
                NodeIndex::new(u32::try_from(slot).unwrap_or(u32::MAX)),
            ))
        })
        .collect()
}

/// Coupled file pairs, undirected, and for every file the files that depend
/// on it.
fn file_pairs(
    state: &RepositoryState,
    files: &BTreeMap<String, NodeIndex>,
) -> (Vec<Pair>, BTreeMap<String, BTreeSet<String>>) {
    let allowed = coupling_relations();
    let mut weights = BTreeMap::<(String, String), BTreeSet<String>>::new();
    let mut dependents = BTreeMap::<String, BTreeSet<String>>::new();
    for node in state.graph().nodes() {
        let Some(origin) = owning_file(node, files) else {
            continue;
        };
        let Some(index) = state.graph().node_index(node.id.as_str()) else {
            continue;
        };
        for edge in state.graph().outgoing_at(index) {
            if !allowed.contains(edge.kind.as_str()) {
                continue;
            }
            let Some(target) = state.graph().node(edge.target.as_str()) else {
                continue;
            };
            let Some(dest) = owning_file(target, files) else {
                continue;
            };
            if origin == dest {
                continue;
            }
            dependents
                .entry(dest.clone())
                .or_default()
                .insert(origin.clone());
            weights
                .entry(ordered(&origin, &dest))
                .or_default()
                .insert(edge.kind.as_str().to_owned());
        }
    }
    let pairs = weights
        .into_iter()
        .map(|((left, right), relations)| Pair {
            left_dir: directory(&left),
            right_dir: directory(&right),
            left,
            right,
            relations,
        })
        .collect();
    (pairs, dependents)
}

fn owning_file(node: &Node, files: &BTreeMap<String, NodeIndex>) -> Option<String> {
    if node.kind == NodeKind::File && files.contains_key(&node.label) {
        return Some(node.label.clone());
    }
    let path = node.span.as_ref()?.file.clone();
    files.contains_key(&path).then_some(path)
}

/// A shared utility: at least `hub_degree` files depend on it, from at least
/// two directories other than its own. What a file itself depends on never
/// makes it a utility.
fn hub_files(dependents: &BTreeMap<String, BTreeSet<String>>, hub_degree: u64) -> BTreeSet<String> {
    dependents
        .iter()
        .filter(|(path, users)| {
            let home = directory(path);
            let territories = users
                .iter()
                .map(|user| directory(user))
                .filter(|territory| *territory != home)
                .collect::<BTreeSet<_>>();
            users.len() as u64 >= hub_degree && territories.len() >= 2
        })
        .map(|(path, _)| path.clone())
        .collect()
}

/// Files grouped by the subsystem their directory merged into. Files with no
/// coupling at all are reported apart, never as one-file communities. A group
/// whose files are mostly shared utilities is a `utility` community.
fn cluster(
    files: &BTreeMap<String, NodeIndex>,
    hubs: &BTreeSet<String>,
    unit_keys: &BTreeMap<String, String>,
    coupled: &BTreeSet<&str>,
) -> Vec<Cluster> {
    let mut groups = BTreeMap::<String, Vec<(String, NodeIndex)>>::new();
    for (path, index) in files {
        if !coupled.contains(path.as_str()) {
            continue;
        }
        let unit = directory(path);
        let key = unit_keys.get(&unit).cloned().unwrap_or(unit);
        groups.entry(key).or_default().push((path.clone(), *index));
    }
    let mut clusters = groups
        .into_iter()
        .map(|(key, members)| {
            let utilities = members
                .iter()
                .filter(|(path, _)| hubs.contains(path))
                .count();
            Cluster {
                key,
                kind: if utilities * 2 > members.len() {
                    "utility"
                } else {
                    "subsystem"
                },
                files: members.iter().map(|(_, index)| *index).collect(),
                paths: members.into_iter().map(|(path, _)| path).collect(),
            }
        })
        .collect::<Vec<_>>();
    clusters.sort_by(|left, right| {
        right
            .files
            .len()
            .cmp(&left.files.len())
            .then_with(|| left.key.cmp(&right.key))
    });
    clusters
}

fn file_keys(clusters: &[Cluster]) -> BTreeMap<String, String> {
    clusters
        .iter()
        .flat_map(|cluster| {
            cluster
                .paths
                .iter()
                .map(|path| (path.clone(), cluster.key.clone()))
        })
        .collect()
}

fn boundaries(
    pairs: &[Pair],
    hubs: &BTreeSet<String>,
    keys: &BTreeMap<String, String>,
) -> Vec<Boundary> {
    pairs
        .iter()
        .filter_map(|pair| {
            let from_key = keys.get(&pair.left)?.clone();
            let to_key = keys.get(&pair.right)?.clone();
            if from_key == to_key {
                return None;
            }
            Some(Boundary {
                from: pair.left.clone(),
                to: pair.right.clone(),
                from_key,
                to_key,
                relation: pair.relations.iter().next()?.clone(),
                why: if hubs.contains(&pair.left) || hubs.contains(&pair.right) {
                    "utility_hub"
                } else {
                    "weak_bridge"
                },
            })
        })
        .collect()
}

pub(super) fn directory(path: &str) -> String {
    match path.rfind('/') {
        Some(index) => path[..index].to_owned(),
        None => "(root)".to_owned(),
    }
}
