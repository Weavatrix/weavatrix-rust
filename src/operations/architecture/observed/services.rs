//! Cross-repository service graph. Absent unless `repositories` is set. The
//! active repository is the first node unless the list already names it or
//! already holds the maximum of eight.

use crate::engine::RepositoryState;
use crate::operations::health::ServiceRepo;
use blazingly_json::{Value, json};

pub(super) fn attach(
    state: &RepositoryState,
    report: &mut Value,
    args: &Value,
) -> Result<(), String> {
    let Some(listed) = args.get("repositories").filter(|value| !value.is_null()) else {
        return Ok(());
    };
    let (listed, active) = with_active(state, listed);
    let mut services = review(&listed)?;
    services["active_repository_included"] = json!(active);
    let Some(detection) = report
        .get_mut("architecture_hypotheses")
        .and_then(Value::as_object_mut)
        .and_then(|object| object.get_mut("detection"))
        .and_then(Value::as_object_mut)
    else {
        return Ok(());
    };
    detection.insert("services".to_owned(), services);
    Ok(())
}

/// The listed repositories with the active one in front when there is room.
/// The flag says whether the active repository is one of the nodes.
fn with_active(state: &RepositoryState, listed: &Value) -> (Value, bool) {
    let Some(items) = listed.as_array() else {
        return (listed.clone(), false);
    };
    let active = std::fs::canonicalize(state.root()).ok();
    let named = items.iter().any(|item| {
        let path = item
            .as_str()
            .or_else(|| item.get("path").and_then(Value::as_str));
        path.and_then(|path| std::fs::canonicalize(path).ok()) == active && active.is_some()
    });
    if named || active.is_none() {
        return (listed.clone(), named);
    }
    if items.is_empty() || items.len() >= 8 {
        return (listed.clone(), false);
    }
    let mut extended = vec![json!(state.root().to_string_lossy())];
    extended.extend(items.iter().cloned());
    (json!(extended), true)
}

fn review(listed: &Value) -> Result<Value, String> {
    let (repos, links) = crate::operations::health::service_repos(listed)?;
    let mut nodes = Vec::new();
    for repo in &repos {
        nodes.push(node(repo)?);
    }
    Ok(assemble(&nodes, &links))
}

fn node(repo: &ServiceRepo) -> Result<Value, String> {
    let engine = crate::Weavatrix::open(&repo.root).map_err(|error| error.to_string())?;
    // The unabridged detection: a digest would hide the gap rows.
    let report = super::unpaged(engine.state())?;
    let detection = &report["architecture_hypotheses"]["detection"];
    let mut value = json!({"name": &repo.name});
    let Some(object) = value.as_object_mut() else {
        return Ok(value);
    };
    object.insert(
        "style".to_owned(),
        detection["architecture"]["name"].clone(),
    );
    object.insert(
        "status".to_owned(),
        detection["architecture"]["status"].clone(),
    );
    object.insert(
        "idiom".to_owned(),
        detection["architecture"]["idiom"].clone(),
    );
    object.insert("health".to_owned(), detection["health"]["status"].clone());
    object.insert("languages".to_owned(), detection["languages"].clone());
    object.insert("patterns".to_owned(), pattern_names(&detection["patterns"]));
    object.insert("gaps".to_owned(), detection["gaps"].clone());
    Ok(value)
}

fn pattern_names(patterns: &Value) -> Value {
    let names = patterns
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item.get("name").and_then(Value::as_str))
        .take(12)
        .collect::<Vec<_>>();
    json!(names)
}

fn assemble(nodes: &[Value], links: &[Value]) -> Value {
    let topology = super::topology::classify(nodes, links);
    let found = super::topology::service_patterns(nodes);
    let pain = super::topology::service_gaps(nodes, links, &topology);
    let spots = super::topology::weak_spots(nodes, links, &topology);
    let mut value = json!({"status": topology.status, "basis": topology.basis});
    let Some(object) = value.as_object_mut() else {
        return value;
    };
    let style = topology.style.map_or(Value::Null, |name| json!(name));
    object.insert("style".to_owned(), style);
    object.insert("nodes".to_owned(), json!(nodes));
    object.insert("links".to_owned(), json!(links));
    object.insert("patterns".to_owned(), found);
    object.insert("gaps".to_owned(), json!(pain));
    object.insert("weak".to_owned(), json!(spots));
    value
}
