use super::low_signal::LowSignalSuppression;
use blazingly_json::{Value, json};
use weavatrix_clone::{CloneFamily, CloneLocation, ClonePair, CloneStatistics};

#[allow(clippy::too_many_arguments)]
pub(super) fn report(
    statistics: &CloneStatistics,
    families: &[CloneFamily],
    pairs: &[ClonePair],
    top: usize,
    suppressed_families: usize,
    suppressed_pairs: usize,
    low_signal: LowSignalSuppression,
) -> Value {
    json!({
        "families": families.iter().take(top).map(|family| json!({
            "id": family.id,
            "members": family.members.iter().map(location).collect::<Vec<_>>(),
            "pairs": family.pair_ids
        })).collect::<Vec<_>>(),
        "pairs": pairs.iter().take(top).map(|pair| json!({
            "id": pair.id,
            "kind": format!("{:?}", pair.kind).to_ascii_lowercase(),
            "similarity_percent": pair.similarity.percent(),
            "left": location(&pair.left),
            "right": location(&pair.right),
            "evidence": {
                "strict_equal": pair.evidence.strict_equal,
                "renamed_equal": pair.evidence.renamed_equal,
                "edit_distance": pair.evidence.edit_distance,
                "compared_tokens": pair.evidence.compared_tokens
            }
        })).collect::<Vec<_>>(),
        "suppressed": {
            "families": suppressed_families,
            "pairs": suppressed_pairs,
            "boilerplate_families": low_signal.boilerplate,
            "declarative_families": low_signal.declarative,
            "detail": "test/classified evidence and router/handler boilerplate are suppressed by default; clone families are otherwise high-recall, while include_declarative=false explicitly suppresses data-only catalogs but keeps model/schema/contract evidence"
        },
        "statistics": {
            "source_files": statistics.source_files,
            "source_tokens": statistics.source_tokens,
            "candidate_pairs": statistics.candidate_pairs,
            "verified_pairs": statistics.verified_pairs
        }
    })
}

/// States where the clone scanner's file set and the graph's differ, only
/// when they did on this run.
pub(super) fn policy_scope(report: &mut Value, policy_pairs: usize, nested_files: usize) {
    if policy_pairs > 0
        && let Some(suppressed) = report.get_mut("suppressed").and_then(Value::as_object_mut)
    {
        suppressed.insert("policy_excluded_pairs".to_owned(), json!(policy_pairs));
        suppressed.insert(
            "policy_detail".to_owned(),
            json!("pairs with a side under an agent worktree or another directory the scan policy prunes are dropped, not counted in pairs; the clone scanner still reads those files, so statistics.source_files includes them"),
        );
    }
    if nested_files > 0
        && let Some(statistics) = report.get_mut("statistics").and_then(Value::as_object_mut)
    {
        statistics.insert("nested_output_files".to_owned(), json!(nested_files));
        statistics.insert(
            "nested_output_detail".to_owned(),
            json!("files under nested build/dist/coverage directories, which the clone scanner skips by name, compared by function fragment only, without exact token-window blocks"),
        );
    }
}

pub(super) fn annotate(
    report: &mut Value,
    repos: &[super::depends::Repo],
    dependencies: Vec<Value>,
) {
    rewrite_families(report);
    let cross = rewrite_pairs(report);
    let Some(object) = report.as_object_mut() else {
        return;
    };
    object.insert("repositories".to_owned(), repo_list(repos));
    object.insert("dependencies".to_owned(), Value::Array(dependencies));
    object.insert("cross_repository_pairs".to_owned(), json!(cross));
}

fn rewrite_families(report: &mut Value) {
    let Some(families) = report.get_mut("families").and_then(Value::as_array_mut) else {
        return;
    };
    for family in families {
        let Some(members) = family.get_mut("members").and_then(Value::as_array_mut) else {
            continue;
        };
        for member in members {
            split_site(member);
        }
    }
}

fn rewrite_pairs(report: &mut Value) -> u64 {
    let Some(pairs) = report.get_mut("pairs").and_then(Value::as_array_mut) else {
        return 0;
    };
    let mut cross = 0_u64;
    for pair in pairs {
        for field in ["left", "right"] {
            if let Some(site) = pair.get_mut(field) {
                split_site(site);
            }
        }
        let left = site_repo(pair, "left");
        let right = site_repo(pair, "right");
        let is_cross = left.zip(right).is_some_and(|(left, right)| left != right);
        if is_cross {
            cross += 1;
        }
        if let Some(object) = pair.as_object_mut() {
            object.insert("cross_repository".to_owned(), json!(is_cross));
        }
    }
    cross
}

fn site_repo<'value>(pair: &'value Value, field: &str) -> Option<&'value str> {
    pair.get(field)
        .and_then(|site| site.get("repository"))
        .and_then(Value::as_str)
}

fn split_site(site: &mut Value) {
    let Some(path) = site.get("path").and_then(Value::as_str).map(str::to_owned) else {
        return;
    };
    let Some((name, relative)) = path.split_once(super::sources::MARK) else {
        return;
    };
    let Some(object) = site.as_object_mut() else {
        return;
    };
    object.insert("repository".to_owned(), json!(name));
    object.insert("path".to_owned(), json!(relative));
}

fn repo_list(repos: &[super::depends::Repo]) -> Value {
    Value::Array(
        repos
            .iter()
            .map(|repo| {
                let mut item = json!({"name": repo.name});
                if let Some(object) = item.as_object_mut() {
                    object.insert(
                        "path".to_owned(),
                        json!(repo.root.to_string_lossy().replace('\\', "/")),
                    );
                }
                item
            })
            .collect(),
    )
}

/// Line and byte extent of the matched region.
///
/// Both ranges are inclusive of whole lines only: the byte offsets bound
/// exactly the text the line range names, so a caller can compare two sites
/// byte for byte and reproduce the evidence.
fn location(location: &CloneLocation) -> Value {
    json!({
        "fragment_id": location.fragment_id,
        "path": location.path,
        "start_line": location.span.start_line,
        "end_line": location.span.end_line,
        "start_byte": location.span.start_byte,
        "end_byte": location.span.end_byte
    })
}
