use crate::engine::RepositoryState;
use crate::operations::{optional_str, optional_u64};
use blazingly_json::{Value, json};
use weavatrix_graph::Graph;

mod budget;
mod files;
mod kind;
mod present;
mod radius;
mod revisions;
mod selection;
mod symbols;
mod texts;
mod walk;

pub(super) const CHANGE_IMPACT_KEYS: &[&str] = &[
    "base",
    "base_ref",
    "head_ref",
    "diff",
    "files",
    "target",
    "depth",
    "max_nodes",
    "precision",
    "max_changed_symbols",
    "include_line_shifts",
    "response_detail",
    "token_budget",
];

pub(super) use files::{explicit_changed_files, worktree_changes};
pub(super) use present::bound as bound_impact;
pub(super) use selection::{PlanBounds, plan_only};

pub(in crate::operations) fn change_impact(
    state: &RepositoryState,
    args: &Value,
) -> Result<Value, String> {
    crate::operations::reject_unknown_arguments("change_impact", args, CHANGE_IMPACT_KEYS)?;
    let mut report = change_impact_unchecked(state, args)?;
    present::bound(&mut report, args)?;
    budget::apply(&mut report, args)?;
    Ok(report)
}

pub(super) fn change_impact_unchecked(
    state: &RepositoryState,
    args: &Value,
) -> Result<Value, String> {
    analyze(state, args, None).map(|(impact, _)| impact)
}

pub(super) fn analyze(
    state: &RepositoryState,
    args: &Value,
    plan: Option<PlanBounds>,
) -> Result<(Value, Option<Value>), String> {
    crate::operations::require_graph_precision(args)?;
    let scope = load_scope(state, args)?;
    let candidate = scope.head.as_ref().unwrap_or(state.graph());
    let origin = if scope.baseline.is_some() {
        scope.base_ref.as_str()
    } else {
        "unavailable"
    };
    let test_plan = plan.map(|bounds| selection::build(state, candidate, &scope, bounds));
    let depth = usize::try_from(optional_u64(args, "depth")?.unwrap_or(2)).unwrap_or(2);
    let max = usize::try_from(optional_u64(args, "max_nodes")?.unwrap_or(40)).unwrap_or(40);
    let (impacts, witnesses, walk_partial) = walk::walk_seeds(
        scope.baseline.as_ref(),
        candidate,
        &scope.seeds,
        origin,
        &scope.head_ref,
        depth,
        max,
    );
    let evidence = if scope.unresolved.is_empty() && !walk_partial {
        "COMPLETE"
    } else {
        "INCOMPLETE"
    };
    let granularity = if scope.seeds.iter().any(|item| item.coarse) || scope.coarse_fallback {
        "file"
    } else {
        "symbol"
    };
    Ok((
        json!({
            "status": "COMPLETE",
            "execution_status": "OK",
            "evidence_completeness": evidence,
            "stop_reason": stop_reason(&scope.unresolved, walk_partial),
            "granularity": granularity,
            "baseline": {"revision": origin, "available": scope.baseline.is_some()},
            "candidate": {"revision": scope.head_ref},
            "changed_files": scope.changed,
            "changed_symbols": scope.seeds.iter().map(symbols::to_json).collect::<Vec<_>>(),
            "unresolved_seeds": scope.unresolved,
            "impact_witnesses": witnesses,
            "impacted_nodes": impacts,
            "documentation": crate::operations::diagram::affected(state, &scope.changed, &impacts),
            "git": scope.git,
            "change_basis": change_basis(&scope.seeds),
            "precision": "graph",
            "semantic_precision": "BOUNDED_STATIC"
        }),
        test_plan,
    ))
}

struct Scope {
    baseline: Option<Graph>,
    head: Option<Graph>,
    base_ref: String,
    head_ref: String,
    changed: Vec<String>,
    git: Value,
    unresolved: Vec<Value>,
    seeds: Vec<symbols::SymbolChange>,
    coarse_fallback: bool,
}

fn load_scope(state: &RepositoryState, args: &Value) -> Result<Scope, String> {
    let expanded = crate::operations::history::expand_range_args(args)?;
    let args = expanded.as_ref().unwrap_or(args);
    let explicit_head = optional_str(args, "head_ref")?;
    let requested = files::explicit_changed_files(args)?;
    let (git, changed) = if explicit_head.is_some() {
        let git = crate::operations::history::changes(state, args)?;
        let listed = requested.unwrap_or_else(|| files::changed_files(&git));
        (git, listed)
    } else {
        files::worktree_changes(state, args, requested)?
    };
    let base_ref = optional_str(args, "base_ref")?
        .or(optional_str(args, "base")?)
        .unwrap_or("HEAD");
    let mut unresolved = Vec::new();
    let baseline =
        revisions::load_graph(state, Some(base_ref), explicit_base(args), &mut unresolved);
    let owned_head = match explicit_head {
        Some(value) => revisions::load_graph(state, Some(value), true, &mut unresolved),
        None => None,
    };
    let candidate = owned_head.as_ref().unwrap_or(state.graph());
    let head_rev = explicit_head.unwrap_or("WORKTREE");
    let mut texts = texts::FileTexts::new();
    revisions::load_texts(state, &changed, base_ref, head_rev, &mut texts);
    let file_query = args.get("files").is_some() || args.get("target").is_some();
    let (seeds, coarse_fallback) = symbols::diff(
        baseline.as_ref(),
        candidate,
        &changed,
        &mut texts,
        file_query,
    );
    mark_missing(&changed, candidate, baseline.as_ref(), &mut unresolved);
    Ok(Scope {
        baseline,
        head: owned_head,
        base_ref: base_ref.to_owned(),
        head_ref: head_rev.to_owned(),
        changed,
        git,
        unresolved,
        seeds,
        coarse_fallback,
    })
}

fn change_basis(seeds: &[symbols::SymbolChange]) -> &'static str {
    let scoped = seeds
        .iter()
        .any(|item| item.change == symbols::ChangeKind::FileScope);
    let measured = seeds
        .iter()
        .any(|item| item.change != symbols::ChangeKind::FileScope);
    match (scoped, measured) {
        (true, false) => "explicit_file",
        (true, true) => "mixed",
        _ => "revision_diff",
    }
}

fn explicit_base(args: &Value) -> bool {
    args.get("base_ref").is_some() || args.get("base").is_some()
}

fn stop_reason(unresolved: &[Value], walk_partial: bool) -> &'static str {
    if unresolved
        .iter()
        .any(|item| item["reason"] == "baseline_unavailable")
    {
        "BASELINE_UNAVAILABLE"
    } else if !unresolved.is_empty() {
        "UNRESOLVED_SEEDS"
    } else if walk_partial {
        "MAX_NODES"
    } else {
        "COMPLETE"
    }
}

fn mark_missing(
    files: &[String],
    candidate: &Graph,
    baseline: Option<&Graph>,
    unresolved: &mut Vec<Value>,
) {
    for path in files {
        let now = radius::file_node(candidate, path).is_some();
        let then = baseline
            .and_then(|graph| radius::file_node(graph, path))
            .is_some();
        if !now && !then {
            unresolved.push(json!({
                "path": path,
                "reason": "missing_file_node",
                "note": "absence from the current graph is not proof of no dependents"
            }));
        }
    }
}
