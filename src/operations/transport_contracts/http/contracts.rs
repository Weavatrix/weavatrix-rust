use super::http_binding::{CallKey, FoundCall, bind, collect};
use super::http_evidence::SourceCache;
use super::http_rows::{EndpointRow, contract_row, truncation_reason, unmatched_row};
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
    let endpoints = &selection.endpoints;
    let endpoints_total = selection.selected.len();
    let shown = selection
        .selected
        .iter()
        .copied()
        .take(max_endpoints)
        .collect::<Vec<_>>();
    let (rows, scan) = scan_rows(endpoints, &shown, clients, args, max_matches)?;
    let mut contracts = Vec::new();
    let mut unmatched = Vec::new();
    let mut truncated = Vec::new();
    for (position, row) in shown.iter().zip(rows) {
        let endpoint = &endpoints[*position];
        if row.total == 0 {
            unmatched.push(unmatched_row(endpoint));
            continue;
        }
        if row.total > per_item {
            truncated.push(format!(
                "{} {} ({})",
                endpoint.method, endpoint.route, row.total
            ));
        }
        contracts.push(contract_row(endpoint, row, per_item, full));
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
    reasons.extend(truncation_reason(&truncated, per_item));
    Ok(json!({
        "status": if reasons.is_empty() { "COMPLETE" } else { "INCOMPLETE" },
        "totals": {
            "endpoints": shown.len(),
            "matches": contracts.len(),
            "callsites": scan.callsites.len(),
            "method_mismatches": scan.method_mismatches.len(),
            "unmatched_endpoints": unmatched.len(),
            "candidate_lines": scan.candidate_lines,
            "unproven_candidate_lines": scan.candidate_lines - scan.proven_lines
        },
        "bounds": {
            "max_endpoints": max_endpoints,
            "endpoints_total": endpoints_total,
            "reached": endpoints_total > max_endpoints,
            "max_matches": max_matches,
            "per_item_limit": per_item,
            "truncated_contracts": truncated.len()
        },
        "filters": selection.filters,
        "completeness": {"complete": reasons.is_empty(), "reasons": reasons},
        "contracts": contracts,
        "unmatched": unmatched
    }))
}

/// Proves and binds client calls for the shown endpoints. Every route that
/// could share a URL with a shown route is searched, so precedence and the
/// method check see all served endpoints; only shown rows receive calls.
fn scan_rows(
    endpoints: &[HttpEndpoint<'_>],
    shown: &[usize],
    clients: &[(String, &RepositoryState)],
    args: &Value,
    max_matches: usize,
) -> Result<(Vec<EndpointRow>, Scan), String> {
    let mut row_of = vec![None; endpoints.len()];
    for (row, position) in shown.iter().enumerate() {
        row_of[*position] = Some(row);
    }
    let mut by_route = BTreeMap::<&str, Vec<usize>>::new();
    for (position, endpoint) in endpoints.iter().enumerate() {
        by_route.entry(&endpoint.route).or_default().push(position);
    }
    let shown_routes = shown
        .iter()
        .map(|position| endpoints[*position].route.as_str())
        .collect::<BTreeSet<_>>();
    let mut scan = Scan::default();
    let mut found = Vec::new();
    for route in by_route.keys().copied() {
        // A root route has no selective literal to search for: an empty
        // query is a tool error, and "/" would match thousands of lines.
        // Routes that cannot share a URL with a shown route are skipped.
        if http_route::route_query(route).is_empty()
            || !shown_routes
                .iter()
                .any(|shown| http_route::routes_overlap(route, shown))
        {
            continue;
        }
        let counted = shown_routes.contains(route);
        for call in route_calls(route, clients, args, max_matches, counted, &mut scan)? {
            found.push((route, call));
        }
    }
    let mut rows = vec![EndpointRow::default(); shown.len()];
    for (key, candidate) in collect(found) {
        let binding = bind(&candidate, endpoints, &by_route);
        let visible = binding
            .targets
            .iter()
            .filter_map(|(position, url_match)| row_of[*position].map(|row| (row, *url_match)))
            .collect::<Vec<_>>();
        if visible.is_empty() {
            continue;
        }
        if binding.mismatch {
            scan.method_mismatches.insert(key.clone());
        }
        scan.callsites.insert(key);
        for (row, url_match) in visible {
            rows[row].push(&candidate.call, url_match, binding.mismatch);
        }
    }
    Ok((rows, scan))
}

fn bound(args: &Value, key: &str, default: u64, maximum: u64) -> Result<usize, String> {
    usize::try_from(
        optional_u64(args, key)?
            .unwrap_or(default)
            .clamp(1, maximum),
    )
    .map_err(|_| format!("{key} is too large"))
}

#[derive(Default)]
struct Scan {
    callsites: BTreeSet<CallKey>,
    method_mismatches: BTreeSet<CallKey>,
    candidate_lines: usize,
    proven_lines: usize,
    truncated_routes: Vec<String>,
}

/// Proven client calls of one route path. Text search only nominates
/// candidate lines; a callsite needs token evidence of an HTTP call whose URL
/// names the path segment by segment. `counted` routes feed the candidate
/// totals; the others are searched only to decide precedence and methods.
fn route_calls(
    route: &str,
    clients: &[(String, &RepositoryState)],
    args: &Value,
    max_matches: usize,
    counted: bool,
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
            scan.candidate_lines += usize::from(counted);
            let Some(callsite) = cache.resolve_callsite(client_state, path, line, route) else {
                continue;
            };
            scan.proven_lines += usize::from(counted);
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
