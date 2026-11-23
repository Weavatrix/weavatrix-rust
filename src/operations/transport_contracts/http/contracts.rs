use super::http_evidence::{HttpMethodEvidence, SourceCache};
use super::http_selection::{HttpEndpoint, select};
use super::{
    BTreeMap, BTreeSet, RepositoryState, Value, http_route, json, optional_str, optional_u64,
};

pub(in crate::operations) fn http_contracts(
    backend: &RepositoryState,
    clients: &[(String, &RepositoryState)],
    args: &Value,
) -> Result<Value, String> {
    let selection = select(backend, args)?;
    let max_endpoints = bound(args, "max_endpoints", 250, 500)?;
    let per_item = bound(args, "per_item_limit", 5, 25)?;
    let max_matches = bound(args, "max_matches", 1_000, 5_000)?;
    let full = optional_str(args, "response_detail")? == Some("full");
    let endpoints_total = selection.endpoints.len();
    let endpoints = selection
        .endpoints
        .into_iter()
        .take(max_endpoints)
        .collect::<Vec<_>>();
    let mut routes = BTreeMap::<&str, Vec<usize>>::new();
    for (position, endpoint) in endpoints.iter().enumerate() {
        routes.entry(&endpoint.route).or_default().push(position);
    }
    let mut rows = vec![EndpointRow::default(); endpoints.len()];
    let mut scan = Scan::default();
    for (route, members) in routes {
        if http_route::route_query(route).is_empty() {
            // A root route has no selective literal to search for. Passing an
            // empty query to the search engine is a tool error; searching for
            // "/" would instead manufacture thousands of unrelated matches.
            // Keep it as an explicit unmatched endpoint.
            continue;
        }
        for call in route_calls(route, clients, args, max_matches, &mut scan)? {
            attach(&call, &endpoints, &members, &mut rows, &mut scan);
        }
    }
    let mut contracts = Vec::new();
    for (endpoint, row) in endpoints.iter().zip(rows) {
        if row.total > 0 {
            contracts.push(contract_row(endpoint, row, per_item, full));
        }
    }
    let mut reasons = Vec::new();
    if endpoints_total > max_endpoints {
        reasons.push(format!(
            "max_endpoints {max_endpoints} examined {max_endpoints} of {endpoints_total} served endpoints; raise max_endpoints or narrow method, path, or changed_files"
        ));
    }
    reasons.extend(scan.truncated_routes.iter().map(|route| {
        format!("max_matches {max_matches} cut the candidate search for {route}; raise max_matches")
    }));
    Ok(json!({
        "status": if reasons.is_empty() { "COMPLETE" } else { "INCOMPLETE" },
        "totals": {
            "endpoints": endpoints.len(),
            "matches": contracts.len(),
            "callsites": scan.callsites.len(),
            "method_mismatches": scan.method_mismatches.len(),
            "unmatched_endpoints": endpoints.len() - contracts.len(),
            "candidate_lines": scan.candidate_lines,
            "unproven_candidate_lines": scan.candidate_lines - scan.proven_lines
        },
        "bounds": {
            "max_endpoints": max_endpoints,
            "endpoints_total": endpoints_total,
            "reached": endpoints_total > max_endpoints,
            "max_matches": max_matches,
            "per_item_limit": per_item
        },
        "filters": selection.filters,
        "completeness": {"complete": reasons.is_empty(), "reasons": reasons},
        "contracts": contracts
    }))
}

fn bound(args: &Value, key: &str, default: u64, maximum: u64) -> Result<usize, String> {
    usize::try_from(
        optional_u64(args, key)?
            .unwrap_or(default)
            .clamp(1, maximum),
    )
    .map_err(|_| format!("{key} is too large"))
}

/// Distinct callsites, so a call two route paths both accept counts once.
type CallKey = (String, String, u32);

#[derive(Default)]
struct Scan {
    callsites: BTreeSet<CallKey>,
    method_mismatches: BTreeSet<CallKey>,
    candidate_lines: usize,
    proven_lines: usize,
    truncated_routes: Vec<String>,
}

#[derive(Clone, Default)]
struct EndpointRow {
    callsites: Vec<Value>,
    affected_files: BTreeSet<String>,
    total: usize,
}

struct FoundCall {
    client: String,
    file: String,
    line: u32,
    method: HttpMethodEvidence,
    url_match: &'static str,
    text: String,
}

/// Proven client calls of one route path. Text search only nominates
/// candidate lines; a callsite needs token evidence of an HTTP call whose URL
/// names the path segment by segment.
fn route_calls(
    route: &str,
    clients: &[(String, &RepositoryState)],
    args: &Value,
    max_matches: usize,
    scan: &mut Scan,
) -> Result<Vec<FoundCall>, String> {
    let mut calls = Vec::new();
    for (client, client_state) in clients {
        let result = super::super::source::search(
            client_state,
            &json!({"query": http_route::route_query(route), "max_results": max_matches}),
        )?;
        if result["truncated"].as_bool() == Some(true) {
            scan.truncated_routes.push(format!("{route} in {client}"));
        }
        let mut cache = SourceCache::new();
        for evidence in result["matches"].as_array().into_iter().flatten() {
            let (Some(path), Some(text), Some(line)) = (
                evidence["path"].as_str(),
                evidence["text"].as_str(),
                evidence["line"]
                    .as_u64()
                    .and_then(|value| u32::try_from(value).ok()),
            ) else {
                continue;
            };
            if !super::super::health::path_is_visible(path, args)
                || !http_route::route_matches(route, text)
            {
                continue;
            }
            scan.candidate_lines += 1;
            let Some(callsite) = cache.resolve_callsite(client_state, path, line, route) else {
                continue;
            };
            scan.proven_lines += 1;
            calls.push(FoundCall {
                client: client.clone(),
                file: path.to_owned(),
                line: callsite.line,
                method: callsite.method,
                url_match: callsite.url_match.as_str(),
                text: callsite.evidence,
            });
        }
    }
    Ok(calls)
}

/// Binds one call to the endpoints of its path. A proven method is a mismatch
/// only when no endpoint of that path accepts it; it then stays visible on
/// every endpoint of the path. An unresolved method stays on all of them.
fn attach(
    call: &FoundCall,
    endpoints: &[HttpEndpoint<'_>],
    members: &[usize],
    rows: &mut [EndpointRow],
    scan: &mut Scan,
) {
    let accepting = match call.method {
        HttpMethodEvidence::Proven(method) => members
            .iter()
            .copied()
            .filter(|member| !call_mismatches(method, &endpoints[*member].method))
            .collect::<Vec<_>>(),
        HttpMethodEvidence::Unresolved => members.to_vec(),
    };
    let mismatch = accepting.is_empty();
    let targets = if mismatch {
        members.to_vec()
    } else {
        accepting
    };
    let key = (call.client.clone(), call.file.clone(), call.line);
    if mismatch {
        scan.method_mismatches.insert(key.clone());
    }
    scan.callsites.insert(key);
    for target in targets {
        let row = &mut rows[target];
        row.total += 1;
        row.affected_files.insert(call.file.clone());
        row.callsites.push(json!({
            "client": call.client,
            "file": call.file,
            "line": call.line,
            "method": call.method.as_json(),
            "method_mismatch": mismatch,
            "match": call.url_match,
            "text": call.text
        }));
    }
}

fn call_mismatches(method: &'static str, backend_method: &str) -> bool {
    HttpMethodEvidence::Proven(method).mismatches(backend_method)
}

fn contract_row(
    endpoint: &HttpEndpoint<'_>,
    row: EndpointRow,
    per_item: usize,
    full: bool,
) -> Value {
    let callsites = row
        .callsites
        .into_iter()
        .take(per_item)
        .map(|mut callsite| {
            if !full && let Some(object) = callsite.as_object_mut() {
                object.remove("text");
            }
            callsite
        })
        .collect::<Vec<_>>();
    let mut contract = json!({
        "key": format!("http:{}:{}", endpoint.method, endpoint.route),
        "transport": "http",
        "method": endpoint.method,
        "path": endpoint.route,
        "backend_endpoint_id": endpoint.node.id.as_str(),
        "callsites": callsites,
        "callsites_truncated": row.total > per_item,
        "affected_files": row.affected_files,
        "callsite_count": row.total
    });
    if full && let Some(object) = contract.as_object_mut() {
        object.insert("backend_endpoint".to_owned(), json!(endpoint.node));
    }
    contract
}
