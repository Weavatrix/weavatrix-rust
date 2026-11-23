use crate::engine::RepositoryState;
#[cfg(feature = "semantic")]
use crate::operations::args::arg_bool;
#[cfg(feature = "semantic")]
use crate::operations::{optional_str, optional_u64};
use blazingly_json::Value;
#[cfg(feature = "semantic")]
use blazingly_json::json;

#[cfg(feature = "semantic")]
use weavatrix_semantic::{
    LinkConfig, SelectionMode, SemanticLinkReport, SemanticLinker, SemanticVector, SeoLinkPolicy,
    SeoPage, VectorCandidateConfig, VectorSemanticLinker,
};

#[cfg(feature = "semantic")]
pub fn semantic_link(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    let query = optional_query(args)?;
    if let Some(value) = args.get("vectors")
        && !value.is_array()
    {
        return Err("vectors must be an array".to_owned());
    }
    let supplied = args.get("vectors").and_then(Value::as_array);
    let has_vectors = supplied.is_some_and(|rows| !rows.is_empty());
    let threshold = min_similarity(args)?;
    if let Some(query) = query.as_deref()
        && !has_vectors
    {
        // Only caller-supplied vectors have a model to name and a link
        // direction to select; a phrase ranking would ignore both.
        for key in ["model", "selection"] {
            if args.get(key).is_some() {
                return Err(format!(
                    "{key} applies only with a non-empty vectors array; a query is ranked with weavatrix-token-hash-v1"
                ));
            }
        }
        let mut report = super::semantic_query::by_phrase(state, query, args, threshold)?;
        if let (Some(floor), Some(object)) = (threshold, report.as_object_mut()) {
            object.insert("min_similarity".to_owned(), json!(floor));
        }
        return Ok(report);
    }
    if !has_vectors {
        return Err(
            "semantic_link needs a text query or a non-empty vectors array. An empty vectors array does not build links. A query is ranked with the deterministic token hash weavatrix-token-hash-v1, which is not a neural embedding"
                .to_owned(),
        );
    }
    let vectors = vectors(args)?;
    let config = link_config(args, SelectionMode::Union)?;
    let report = link(state, &vectors, config, None)?;
    Ok(report_json(&report))
}

/// `min_similarity` as a fraction: 0..1 as given, above 1 through 100 as a
/// percentage. Anything else is an error rather than a filter that passes all.
#[cfg(feature = "semantic")]
fn min_similarity(args: &Value) -> Result<Option<f64>, String> {
    let Some(value) = args.get("min_similarity") else {
        return Ok(None);
    };
    let number = value
        .as_f64()
        .filter(|number| number.is_finite() && (0.0..=100.0).contains(number))
        .ok_or_else(|| "min_similarity must be a number from 0 to 100".to_owned())?;
    Ok(Some(if number > 1.0 { number / 100.0 } else { number }))
}

#[cfg(feature = "semantic")]
fn optional_query(args: &Value) -> Result<Option<String>, String> {
    match crate::operations::optional_str(args, "query")? {
        Some(query) if !query.trim().is_empty() => Ok(Some(query.to_owned())),
        Some(_) => Err("query must contain at least one letter or digit".to_owned()),
        None => Ok(None),
    }
}

#[cfg(not(feature = "semantic"))]
pub fn semantic_link(_state: &RepositoryState, _args: &Value) -> Result<Value, String> {
    Err("semantic capability is not compiled".to_owned())
}

#[allow(dead_code)]
#[cfg(feature = "semantic")]
pub fn seo_links(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    let vectors = vectors(args)?;
    let pages = args
        .get("pages")
        .and_then(Value::as_array)
        .ok_or_else(|| "pages must be an array".to_owned())?
        .iter()
        .map(page)
        .collect::<Result<Vec<_>, _>>()?;
    let policy = SeoLinkPolicy::new(pages)
        .map_err(|error| error.to_string())?
        .with_cross_language(arg_bool(args, "allow_cross_language").unwrap_or(false));
    let config = link_config(args, SelectionMode::Directed)?;
    let report = link(state, &vectors, config, Some(&policy))?;
    Ok(json!({
        "recommendations": report.edges(),
        "statistics": report_json(&report),
        "evidence": "INFERRED",
        "mutation": "NONE",
        "crawler": "CALLER_BOUNDARY"
    }))
}

#[allow(dead_code)]
#[cfg(not(feature = "semantic"))]
pub fn seo_links(_state: &RepositoryState, _args: &Value) -> Result<Value, String> {
    Err("semantic capability is not compiled".to_owned())
}

#[cfg(feature = "semantic")]
fn vectors(args: &Value) -> Result<Vec<SemanticVector>, String> {
    args.get("vectors")
        .and_then(Value::as_array)
        .ok_or_else(|| "vectors must be an array".to_owned())?
        .iter()
        .map(|item| {
            let node = item
                .get("node")
                .and_then(Value::as_str)
                .ok_or_else(|| "vector.node must be a string".to_owned())?;
            let values = item
                .get("values")
                .ok_or_else(|| "vector.values must be an array".to_owned())
                .and_then(|values| {
                    super::args::vector_values(values, "vector.values must be an array")
                })?;
            SemanticVector::new(node, values).map_err(|error| error.to_string())
        })
        .collect()
}

#[cfg(feature = "semantic")]
fn link_config(args: &Value, default_selection: SelectionMode) -> Result<LinkConfig, String> {
    let selection = match optional_str(args, "selection")? {
        Some("mutual") => SelectionMode::Mutual,
        Some("directed") => SelectionMode::Directed,
        Some("union") => SelectionMode::Union,
        None => default_selection,
        Some(other) => {
            return Err(format!(
                "selection must be union, mutual, or directed, not {other:?}"
            ));
        }
    };
    let top_k = match optional_u64(args, "top_k")? {
        None => 8,
        Some(0) => return Err("top_k must be at least 1".to_owned()),
        Some(value) => usize::try_from(value).unwrap_or(usize::MAX),
    };
    Ok(LinkConfig::new(
        optional_str(args, "model")?.unwrap_or("caller-supplied"),
        min_similarity(args)?.unwrap_or(0.78),
        top_k,
    )
    .with_selection(selection))
}

#[cfg(feature = "semantic")]
fn link(
    state: &RepositoryState,
    vectors: &[SemanticVector],
    config: LinkConfig,
    policy: Option<&SeoLinkPolicy>,
) -> Result<SemanticLinkReport, String> {
    macro_rules! run {
        ($linker:expr) => {{
            let linker = $linker;
            apply_policy(
                policy,
                || {
                    linker
                        .link(state.graph(), vectors)
                        .map_err(|error| error.to_string())
                },
                |policy| {
                    linker
                        .link_with_policy(state.graph(), vectors, policy)
                        .map_err(|error| error.to_string())
                },
            )
        }};
    }

    let dimensions = vectors.first().map_or(0, SemanticVector::dimension);
    if vectors.len() >= 2_000 {
        let linker = VectorSemanticLinker::new(config, VectorCandidateConfig::new(dimensions))
            .map_err(|error| error.to_string())?;
        return run!(linker);
    }
    let linker = SemanticLinker::new(config).map_err(|error| error.to_string())?;
    run!(linker)
}

#[cfg(feature = "semantic")]
fn apply_policy(
    policy: Option<&SeoLinkPolicy>,
    without: impl FnOnce() -> Result<SemanticLinkReport, String>,
    with: impl FnOnce(&SeoLinkPolicy) -> Result<SemanticLinkReport, String>,
) -> Result<SemanticLinkReport, String> {
    match policy {
        Some(policy) => with(policy),
        None => without(),
    }
}

#[allow(dead_code)]
#[cfg(feature = "semantic")]
fn page(value: &Value) -> Result<SeoPage, String> {
    let node = value
        .get("node")
        .and_then(Value::as_str)
        .ok_or_else(|| "page.node must be a string".to_owned())?
        .parse()
        .map_err(|error: weavatrix_graph::GraphError| error.to_string())?;
    let mut page = SeoPage::new(
        node,
        value
            .get("site")
            .and_then(Value::as_str)
            .ok_or_else(|| "page.site must be a string".to_owned())?,
        value
            .get("canonical")
            .and_then(Value::as_str)
            .ok_or_else(|| "page.canonical must be a string".to_owned())?,
    )
    .map_err(|error| error.to_string())?;
    if let Some(language) = value.get("language").and_then(Value::as_str) {
        page = page
            .with_language(language)
            .map_err(|error| error.to_string())?;
    }
    page = page
        .with_source_eligible(
            value
                .get("source_eligible")
                .and_then(Value::as_bool)
                .unwrap_or(true),
        )
        .with_target_eligible(
            value
                .get("target_eligible")
                .and_then(Value::as_bool)
                .unwrap_or(true),
        )
        .with_cornerstone(
            value
                .get("cornerstone")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        )
        .with_orphan(
            value
                .get("orphan")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        )
        .with_target_priority(
            value
                .get("target_priority")
                .and_then(Value::as_u64)
                .and_then(|value| u32::try_from(value).ok())
                .unwrap_or(0),
        );
    for target in value
        .get("existing_targets")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        page = page.with_existing_target(
            target
                .parse()
                .map_err(|error: weavatrix_graph::GraphError| error.to_string())?,
        );
    }
    Ok(page)
}

#[cfg(feature = "semantic")]
fn report_json(report: &SemanticLinkReport) -> Value {
    json!({
        "vector_count": report.vector_count(),
        "dimension": report.dimension(),
        "comparisons": report.comparisons(),
        "pairs": report.pair_count(),
        "edges": report.edges(),
        "candidate_backend": report.candidate_backend().as_str(),
        "candidate_exact": report.candidate_backend().is_exact(),
        "policy": report.policy_id()
    })
}
