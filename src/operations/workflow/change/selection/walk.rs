use super::dispatch::{Evidence, Need, Proof, Step};
use super::{PlanBounds, Suite, SymbolChange, Witness, http, is_test_only, summary};
use crate::operations::{health::is_test_suite, node_path};
use std::collections::{BTreeMap, BTreeSet};
use weavatrix_graph::{EdgeKind, Graph, NodeIndex};

type Position = (NodeIndex, Vec<Need>);

struct Visit {
    position: Position,
    parent: Option<usize>,
    depth: usize,
    proofs: Vec<Proof>,
}

pub(super) fn witnesses<'graph>(
    graph: &'graph Graph,
    seed: &SymbolChange,
    bounds: PlanBounds,
    live_files: &BTreeSet<&str>,
    suites: &mut BTreeMap<&'graph str, Suite<'graph>>,
    limits: &mut BTreeSet<&'static str>,
    (evidence, http): (&mut Evidence<'_>, &mut http::Evidence<'_, 'graph>),
) -> bool {
    let Some(start) = graph.node_index(&seed.id) else {
        return false;
    };
    let position = (start, Vec::new());
    let mut visited = BTreeSet::from([position.clone()]);
    let mut visits = vec![Visit {
        position,
        parent: None,
        depth: 0,
        proofs: Vec::new(),
    }];
    let mut current = 0;
    let mut witnessed = false;
    while current < visits.len() {
        let visit = &visits[current];
        let index = visit.position.0;
        let depth = visit.depth;
        let pending = visit.position.1.clone();
        if pending.is_empty()
            && let Some(requests) = http.at(index, limits)
        {
            witnessed |= attach_http(
                requests,
                live_files,
                suites,
                &witness(graph, seed, current, &visits),
            );
        }
        if depth > 0
            && pending.is_empty()
            && let Some(file) = test_file(graph, index).filter(|path| live_files.contains(*path))
        {
            let suite = suites.entry(file).or_default();
            if suite
                .witness
                .as_ref()
                .is_none_or(|w| depth + 1 < w.chain.len())
            {
                suite.witness = Some(witness(graph, seed, current, &visits));
            }
            witnessed = true;
        } else {
            for edge in graph
                .incoming_at(index)
                .filter(|edge| edge.kind == EdgeKind::Calls)
            {
                let Some(caller) = graph.node_index(edge.source.as_str()) else {
                    continue;
                };
                let Some(node) = graph.node_at(caller) else {
                    continue;
                };
                let (needs, proofs) = match evidence.cross(caller, node, edge, &pending) {
                    Step::Reaches(needs, proofs) => (needs, proofs),
                    Step::DifferentKey => continue,
                    Step::Unresolved => {
                        limits.insert("dispatch_key_unresolved");
                        continue;
                    }
                };
                let position = (caller, needs);
                if visited.contains(&position) {
                    continue;
                }
                if depth >= bounds.depth {
                    limits.insert("depth");
                } else if visits.len() >= bounds.max_nodes {
                    limits.insert("max_nodes");
                } else {
                    visited.insert(position.clone());
                    visits.push(Visit {
                        position,
                        parent: Some(current),
                        depth: depth + 1,
                        proofs,
                    });
                }
            }
        }
        current += 1;
    }
    witnessed
}

fn attach_http<'graph>(
    requests: &BTreeMap<&'graph str, http::Proof<'graph>>,
    live_files: &BTreeSet<&str>,
    suites: &mut BTreeMap<&'graph str, Suite<'graph>>,
    witness: &Witness,
) -> bool {
    let mut found = false;
    for (&file, proof) in requests
        .iter()
        .filter(|(file, _)| live_files.contains(**file))
    {
        suites.entry(file).or_default().http.add(proof, witness);
        found = true;
    }
    found
}

fn witness(graph: &Graph, seed: &SymbolChange, current: usize, visits: &[Visit]) -> Witness {
    let (chain, dispatch) = explanation(graph, current, visits);
    Witness {
        symbol: summary(seed, Some(graph)),
        chain,
        historical: seed.use_baseline,
        dispatch,
    }
}

fn test_file(graph: &Graph, index: NodeIndex) -> Option<&str> {
    let node = graph.node_at(index)?;
    let path = node_path(node)?;
    (is_test_suite(path) || is_test_only(node)).then_some(path)
}

fn explanation(graph: &Graph, mut current: usize, visits: &[Visit]) -> (Vec<String>, Vec<Proof>) {
    let mut chain = Vec::new();
    let mut dispatch = Vec::new();
    loop {
        let visit = &visits[current];
        if let Some(node) = graph.node_at(visit.position.0) {
            chain.push(node.label.clone());
        }
        for proof in &visit.proofs {
            if !dispatch.contains(proof) {
                dispatch.push(proof.clone());
            }
        }
        let Some(parent) = visit.parent else {
            return (chain, dispatch);
        };
        current = parent;
    }
}
