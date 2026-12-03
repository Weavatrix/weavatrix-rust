//! Test plans use the same revision graphs and declaration diff as impact.

use super::{
    Scope, load_scope,
    symbols::{ChangeKind, SymbolChange},
};
use crate::engine::RepositoryState;
use crate::operations::{health::is_test_suite, node_path, optional_u64};
use blazingly_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use weavatrix_graph::{AttributeValue, EdgeKind, Graph, Node, NodeIndex};

const MAX_SYMBOLS: usize = 64;
const GAP_ROWS: usize = 5;

#[derive(Clone, Copy)]
pub(in crate::operations::workflow) struct PlanBounds {
    depth: usize,
    max_nodes: usize,
    max_tests: usize,
}

impl Default for PlanBounds {
    fn default() -> Self {
        Self {
            depth: 6,
            max_nodes: 1_000,
            max_tests: 5,
        }
    }
}

impl PlanBounds {
    pub(in crate::operations::workflow) fn from_args(args: &Value) -> Result<Self, String> {
        let bound = |key, default, maximum| {
            optional_u64(args, key).map(|value| {
                value.map_or(default, |limit| {
                    usize::try_from(limit).unwrap_or(maximum).clamp(1, maximum)
                })
            })
        };
        let defaults = Self::default();
        Ok(Self {
            depth: bound("depth", defaults.depth, 6)?,
            max_nodes: bound("max_nodes", defaults.max_nodes, 2_000)?,
            max_tests: bound("max_tests", defaults.max_tests, 50)?,
        })
    }
}

pub(in crate::operations::workflow) fn plan_only(
    state: &RepositoryState,
    args: &Value,
) -> Result<Value, String> {
    let bounds = PlanBounds::from_args(args)?;
    let scope = load_scope(state, args)?;
    Ok(build(
        scope.head.as_ref().unwrap_or(state.graph()),
        &scope,
        bounds,
    ))
}

#[derive(Default)]
struct Suite {
    changed: bool,
    witness: Option<Witness>,
}

struct Witness {
    symbol: Value,
    chain: Vec<String>,
    historical: bool,
}

pub(super) fn build(candidate: &Graph, scope: &Scope, bounds: PlanBounds) -> Value {
    // Never present worktree calls as evidence for a requested but missing head.
    if scope.head_ref != "WORKTREE" && scope.head.is_none() {
        return json!({"status": "INCOMPLETE", "reason": "candidate_revision_unavailable", "tests": [], "candidate": scope.head_ref});
    }
    let mut suites = BTreeMap::<&str, Suite>::new();
    let live_files = candidate
        .nodes()
        .iter()
        .filter(|node| node.kind == weavatrix_graph::NodeKind::File)
        .map(|node| node.label.as_str())
        .collect::<BTreeSet<_>>();
    for file in &scope.changed {
        if is_test_suite(file) && live_files.contains(file.as_str()) {
            suites.entry(file).or_default().changed = true;
        }
    }
    let seeds = scope.seeds.iter().filter(|seed| {
        seed.change.walk() && seed.path.as_deref().is_none_or(|path| !is_test_suite(path))
    });
    let mut gaps = Vec::new();
    let mut gaps_total = 0;
    let mut limits = BTreeSet::new();
    for (index, seed) in seeds.enumerate() {
        let graph = if seed.use_baseline {
            scope.baseline.as_ref()
        } else {
            Some(candidate)
        };
        if graph
            .and_then(|graph| graph.node(&seed.id))
            .is_some_and(is_test_only)
        {
            if seed.change != ChangeKind::FileScope
                && let Some(file) = seed
                    .path
                    .as_deref()
                    .filter(|path| live_files.contains(path))
            {
                suites.entry(file).or_default().changed = true;
            }
            continue;
        }
        if index >= MAX_SYMBOLS {
            limits.insert("max_symbols");
        }
        let witnessed = index < MAX_SYMBOLS
            && !seed.coarse
            && graph.is_some_and(|graph| {
                walk(graph, seed, bounds, &live_files, &mut suites, &mut limits)
            });
        if !witnessed {
            gaps_total += 1;
            if gaps.len() < GAP_ROWS {
                gaps.push(summary(seed, graph));
            }
        }
    }
    let mut ranked = suites.into_iter().collect::<Vec<_>>();
    ranked.sort_by_key(|(path, suite)| {
        (
            !suite.changed,
            suite.witness.as_ref().map_or(usize::MAX, |w| w.chain.len()),
            *path,
        )
    });
    let tests = ranked
        .iter()
        .take(bounds.max_tests)
        .map(|(path, suite)| row(path, suite))
        .collect::<Vec<_>>();
    if tests.len() < ranked.len() {
        limits.insert("max_tests");
    }
    let scope_available = scope.unresolved.is_empty() && !scope.coarse_fallback;
    let complete = scope_available && limits.is_empty() && gaps_total == 0;
    json!({
        "status": if complete { "COMPLETE" } else { "INCOMPLETE" },
        "candidate": scope.head_ref,
        "tests": tests,
        "test_candidates_total": ranked.len(),
        "unconfirmed_symbols": gaps,
        "unconfirmed_symbols_total": gaps_total,
        "unresolved_scope_total": scope.unresolved.len(),
        "limits": limits.into_iter().collect::<Vec<_>>(),
        "evidence": "static_call_paths",
        "fallback": {"detail": "candidates", "evidence": "file_dependencies"}
    })
}

fn walk<'a>(
    graph: &'a Graph,
    seed: &SymbolChange,
    bounds: PlanBounds,
    live_files: &BTreeSet<&str>,
    suites: &mut BTreeMap<&'a str, Suite>,
    limits: &mut BTreeSet<&'static str>,
) -> bool {
    let Some(start) = graph.node_index(&seed.id) else {
        return false;
    };
    let mut queue = VecDeque::from([(start, 0)]);
    let mut parents = BTreeMap::from([(start, start)]);
    let mut witnessed = false;
    while let Some((index, depth)) = queue.pop_front() {
        let Some(node) = graph.node_at(index) else {
            continue;
        };
        if depth > 0
            && let Some(file) = node_path(node)
            && (is_test_suite(file) || is_test_only(node))
            && live_files.contains(file)
        {
            let suite = suites.entry(file).or_default();
            if suite
                .witness
                .as_ref()
                .is_none_or(|w| depth + 1 < w.chain.len())
            {
                suite.witness = Some(Witness {
                    symbol: summary(seed, Some(graph)),
                    chain: chain(graph, index, start, &parents),
                    historical: seed.use_baseline,
                });
            }
            witnessed = true;
            continue;
        }
        for edge in graph
            .incoming_at(index)
            .filter(|edge| edge.kind == EdgeKind::Calls)
        {
            let Some(caller) = graph.node_index(edge.source.as_str()) else {
                continue;
            };
            if parents.contains_key(&caller) {
                continue;
            }
            if depth == bounds.depth {
                limits.insert("depth");
            } else if parents.len() >= bounds.max_nodes {
                limits.insert("max_nodes");
            } else {
                parents.insert(caller, index);
                queue.push_back((caller, depth + 1));
            }
        }
    }
    witnessed
}

fn chain(
    graph: &Graph,
    mut at: NodeIndex,
    start: NodeIndex,
    parents: &BTreeMap<NodeIndex, NodeIndex>,
) -> Vec<String> {
    let mut names = Vec::new();
    while let Some(node) = graph.node_at(at) {
        names.push(node.label.clone());
        if at == start {
            break;
        }
        at = parents[&at];
    }
    names
}

fn summary(seed: &SymbolChange, graph: Option<&Graph>) -> Value {
    let line = graph
        .and_then(|graph| graph.node(&seed.id))
        .and_then(|node| node.span.as_ref())
        .map(|span| span.start.line);
    json!({"symbol": seed.label, "path": seed.path, "line": line, "change": seed.change.as_str()})
}

fn is_test_only(node: &Node) -> bool {
    node.attributes.get("test_only") == Some(&AttributeValue::Bool(true))
}

fn row(path: &str, suite: &Suite) -> Value {
    let kind = if suite.changed {
        "changed_test"
    } else {
        "symbol_call_path"
    };
    if let Some(witness) = &suite.witness {
        json!({"path": path, "reason": kind, "via": witness.chain, "change": witness.symbol,
            "side": if witness.historical { "baseline" } else { "candidate" }})
    } else {
        json!({"path": path, "reason": kind})
    }
}
