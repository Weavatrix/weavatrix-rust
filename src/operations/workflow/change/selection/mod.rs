//! Test plans use the same revision graphs and declaration diff as impact.

mod dispatch;
mod http;
mod source;
mod walk;

use super::{
    Scope, load_scope,
    symbols::{ChangeKind, SymbolChange},
};
use crate::engine::RepositoryState;
use crate::operations::{health::is_test_suite, optional_u64};
use blazingly_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use weavatrix_graph::{AttributeValue, Graph, Node};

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
        state,
        scope.head.as_ref().unwrap_or(state.graph()),
        &scope,
        bounds,
    ))
}

#[derive(Default)]
struct Suite<'graph> {
    changed: bool,
    witness: Option<Witness>,
    http: http::Witnesses<'graph>,
}

struct Witness {
    symbol: Value,
    chain: Vec<String>,
    historical: bool,
    dispatch: Vec<dispatch::Proof>,
}

pub(super) fn build(
    state: &RepositoryState,
    candidate: &Graph,
    scope: &Scope,
    bounds: PlanBounds,
) -> Value {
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
    let mut current = dispatch::Evidence::new(state, &scope.head_ref);
    let mut baseline = dispatch::Evidence::new(state, &scope.base_ref);
    let mut candidate_http = http::Evidence::new(state, candidate, &scope.head_ref, &scope.changed);
    let mut baseline_http = scope
        .baseline
        .as_ref()
        .map(|graph| http::Evidence::new(state, graph, &scope.base_ref, &scope.changed));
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
                let (dispatch, http) = if seed.use_baseline {
                    (
                        &mut baseline,
                        baseline_http.as_mut().expect("baseline graph available"),
                    )
                } else {
                    (&mut current, &mut candidate_http)
                };
                walk::witnesses(
                    graph,
                    seed,
                    bounds,
                    &live_files,
                    &mut suites,
                    &mut limits,
                    (dispatch, http),
                )
            });
        if !witnessed {
            gaps_total += 1;
            if gaps.len() < GAP_ROWS {
                gaps.push(summary(seed, graph));
            }
        }
    }
    render(scope, bounds, suites, &gaps, gaps_total, limits)
}

fn render(
    scope: &Scope,
    bounds: PlanBounds,
    suites: BTreeMap<&str, Suite<'_>>,
    gaps: &[Value],
    gaps_total: usize,
    mut limits: BTreeSet<&'static str>,
) -> Value {
    let mut ranked = suites.into_iter().collect::<Vec<_>>();
    ranked.sort_by_key(|(path, suite)| {
        (
            !suite.changed,
            suite.witness.is_none(),
            std::cmp::Reverse(suite.http.changes()),
            suite
                .witness
                .as_ref()
                .map(|w| w.chain.len())
                .or_else(|| suite.http.distance())
                .unwrap_or(usize::MAX),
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

fn row(path: &str, suite: &Suite<'_>) -> Value {
    let kind = if suite.changed {
        "changed_test"
    } else if suite.witness.is_none() {
        "symbol_http_path"
    } else {
        "symbol_call_path"
    };
    let mut output = if let Some(witness) = &suite.witness {
        let mut row = json!({"path": path, "reason": kind, "via": witness.chain, "change": witness.symbol,
            "side": if witness.historical { "baseline" } else { "candidate" }});
        if !witness.dispatch.is_empty()
            && let Some(fields) = row.as_object_mut()
        {
            fields.insert("dispatch".to_owned(), json!(witness.dispatch));
        }
        row
    } else {
        json!({"path": path, "reason": kind})
    };
    suite.http.render(&mut output);
    output
}
