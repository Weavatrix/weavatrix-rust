use super::model::ContractResults;
use crate::engine::RepositoryState;
use crate::operations::optional_str;
use crate::operations::transport_contracts::{
    empty_typed_contracts, event_contracts, http_contracts, typed_api_contracts,
};
use blazingly_json::{Value, json};

pub(super) fn analyze(
    backend: &RepositoryState,
    clients: &[(String, &RepositoryState)],
    args: &Value,
) -> Result<ContractResults, String> {
    let transport = optional_str(args, "transport")?.unwrap_or("all");
    if !matches!(transport, "all" | "http" | "graphql" | "grpc" | "event") {
        return Err("transport must be all, http, graphql, grpc, or event".to_owned());
    }
    let http = if matches!(transport, "all" | "http") {
        http_contracts(backend, clients, args)?
    } else {
        empty_contracts(&json!({"endpoints": 0, "matches": 0, "method_mismatches": 0}))
    };
    let events = if matches!(transport, "all" | "event") {
        event_contracts(backend, clients, args)?
    } else {
        empty_contracts(&json!({"contracts": 0, "matches": 0}))
    };
    let graphql = typed_contract(transport, "graphql", backend, clients, args)?;
    let grpc = typed_contract(transport, "grpc", backend, clients, args)?;
    Ok(ContractResults {
        transport: transport.to_owned(),
        http,
        events,
        graphql,
        grpc,
    })
}

fn empty_contracts(totals: &Value) -> Value {
    json!({
        "status": "NOT_APPLICABLE",
        "totals": totals,
        "contracts": []
    })
}

fn typed_contract(
    requested: &str,
    transport: &str,
    backend: &RepositoryState,
    clients: &[(String, &RepositoryState)],
    args: &Value,
) -> Result<Value, String> {
    if matches!(requested, "all") || requested == transport {
        typed_api_contracts(backend, clients, args, transport)
    } else {
        Ok(empty_typed_contracts(transport))
    }
}

pub(super) fn completeness_reasons(results: &ContractResults) -> Vec<String> {
    [
        &results.http,
        &results.events,
        &results.graphql,
        &results.grpc,
    ]
    .into_iter()
    .flat_map(|result| {
        result
            .pointer("/completeness/reasons")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
    })
    .filter_map(Value::as_str)
    .map(str::to_owned)
    .collect()
}

pub(super) fn evidence(results: &ContractResults) -> Vec<Value> {
    let mut evidence = contracts(&results.http)
        .chain(contracts(&results.events))
        .chain(contracts(&results.graphql))
        .chain(contracts(&results.grpc))
        .cloned()
        .collect::<Vec<_>>();
    evidence.sort_by(|left, right| {
        left["key"]
            .as_str()
            .unwrap_or_default()
            .cmp(right["key"].as_str().unwrap_or_default())
    });
    evidence
}

pub(super) fn matches(results: &ContractResults) -> Vec<Value> {
    contracts(&results.http)
        .chain(array(&results.events, "matches"))
        .chain(array(&results.graphql, "matches"))
        .chain(array(&results.grpc, "matches"))
        .cloned()
        .collect()
}

/// Every endpoint no client reaches, as checkable rows sorted by key: HTTP
/// rows carry method, path, and the declaring file and line; GraphQL and gRPC
/// rows carry the signature and the declaring span. Its length equals the
/// `unmatched_endpoints` count.
pub(super) fn unmatched_rows(results: &ContractResults) -> Vec<Value> {
    let typed = [&results.graphql, &results.grpc]
        .into_iter()
        .flat_map(contracts)
        .filter(|row| row["matched"].as_bool() == Some(false))
        .map(|row| {
            let declared = &row["backend"][0];
            json!({
                "key": row["key"].clone(),
                "transport": row["transport"].clone(),
                "signature": row["signature"].clone(),
                "file": declared["file"].clone(),
                "line": declared["line"].clone()
            })
        });
    let mut rows = array(&results.http, "unmatched")
        .cloned()
        .chain(typed)
        .collect::<Vec<_>>();
    rows.sort_by(|left, right| {
        left["key"]
            .as_str()
            .unwrap_or_default()
            .cmp(right["key"].as_str().unwrap_or_default())
    });
    rows
}

fn contracts(value: &Value) -> impl Iterator<Item = &Value> {
    array(value, "contracts")
}

fn array<'value>(value: &'value Value, key: &str) -> impl Iterator<Item = &'value Value> {
    value[key].as_array().into_iter().flatten()
}
