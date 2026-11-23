use super::contracts;
use super::model::{ContractResults, EvidencePage, TraceSummary};
use crate::engine::RepositoryState;
use blazingly_json::{Value, json};
use std::collections::BTreeSet;

pub(super) fn summarize(results: &ContractResults) -> TraceSummary {
    let http_mismatches = total(&results.http, "method_mismatches");
    let event_mismatches = total(&results.events, "mismatches");
    let typed_mismatches =
        total(&results.graphql, "mismatches") + total(&results.grpc, "mismatches");
    let matched = [
        &results.http,
        &results.events,
        &results.graphql,
        &results.grpc,
    ]
    .into_iter()
    .map(|result| total(result, "matches"))
    .sum();
    let verdict = if typed_mismatches > 0 {
        "TYPED_API_CONTRACT_MISMATCH"
    } else if event_mismatches > 0 {
        "EVENT_CONTRACT_MISMATCH"
    } else if http_mismatches > 0 {
        "HTTP_METHOD_MISMATCH"
    } else if matched > 0 {
        "MATCHED"
    } else {
        "NO_STATIC_CLIENT_MATCH"
    };
    TraceSummary {
        verdict,
        http_mismatches,
        event_mismatches,
        typed_mismatches,
        matched,
    }
}

pub(super) fn build(
    backend: &RepositoryState,
    clients: &BTreeSet<&str>,
    results: &ContractResults,
    page: &EvidencePage,
    reasons: &[String],
    summary: &TraceSummary,
) -> Value {
    let has_more = page.end < page.total_items;
    let next_cursor = has_more.then(|| format!("v1:{}", page.end));
    let keys = page
        .items
        .iter()
        .filter_map(|item| item["key"].as_str())
        .collect::<BTreeSet<_>>();
    let all_matches = contracts::matches(results);
    let matches_total = all_matches.len();
    let matched_contracts = all_matches
        .into_iter()
        .filter(|row| on_page(row, &keys))
        .collect::<Vec<_>>();
    let unmatched = contracts::unmatched_endpoints(results);
    let status = if reasons.is_empty() {
        "COMPLETE"
    } else {
        "INCOMPLETE"
    };
    json!({
        "crossRepoContractV": 1,
        "status": status,
        "verdict": {
            "code": summary.verdict,
            "method_mismatches": summary.http_mismatches,
            "event_mismatches": summary.event_mismatches,
            "typed_contract_mismatches": summary.typed_mismatches,
            "matched_contracts": summary.matched
        },
        "repositories": {
            "backend": backend.root(),
            "clients": clients
        },
        "transport": results.transport,
        "http": paged_block(&results.http, &keys),
        "graphql": paged_block(&results.graphql, &keys),
        "grpc": paged_block(&results.grpc, &keys),
        "transport_contracts": paged_block(&results.events, &keys),
        "matches": matched_contracts,
        "matches_total": matches_total,
        "unmatched_endpoints": unmatched,
        "evidencePage": {
            "detail": page.detail,
            "offset": page.offset,
            "page_size": page.page_size,
            "total_items": page.total_items,
            "returned_items": page.items.len(),
            "has_more": has_more,
            "next_cursor": next_cursor,
            "items": page.items
        },
        "completeness": {
            "complete": reasons.is_empty(),
            "status": status,
            "reasons": reasons
        },
        "paging": "contracts arrays and matches hold the rows of this evidence page; totals and contracts_total count every row",
        "precision": "lossless-parser-derived GraphQL/protobuf contracts, exact typed graph matches, event semantics, and HTTP URLs matched segment by segment from literals, ${...} templates, and + concatenations (a leading dynamic part is a base URL, an inner one one path segment)",
        "dynamic_contracts": {
            "evaluated": true,
            "method": "bounded static candidates plus revision-bound runtime evidence when supplied"
        },
        "source_mutation": "NONE",
        "network": "NONE"
    })
}

fn total(value: &Value, key: &str) -> u64 {
    value["totals"][key].as_u64().unwrap_or(0)
}

fn on_page(row: &Value, keys: &BTreeSet<&str>) -> bool {
    row["key"].as_str().is_some_and(|key| keys.contains(key))
}

/// One transport block whose contract rows are bounded by the evidence page.
fn paged_block(block: &Value, keys: &BTreeSet<&str>) -> Value {
    let mut block = block.clone();
    let Some(rows) = block["contracts"].as_array() else {
        return block;
    };
    let total = rows.len();
    let kept = rows
        .iter()
        .filter(|row| on_page(row, keys))
        .cloned()
        .collect::<Vec<_>>();
    if let Some(object) = block.as_object_mut() {
        object.insert("contracts".to_owned(), Value::Array(kept));
        object.insert("contracts_total".to_owned(), json!(total));
    }
    block
}
