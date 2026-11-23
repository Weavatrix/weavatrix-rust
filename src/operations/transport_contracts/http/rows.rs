//! The rows an HTTP contract trace returns: matched contracts with their
//! bounded callsites, endpoints no client reaches, and the reason a
//! `per_item_limit` cut makes the answer INCOMPLETE.

use super::http_binding::FoundCall;
use super::http_selection::HttpEndpoint;
use super::{BTreeSet, Value, json};

/// Contract names a dropped-callsite reason lists before it summarizes.
const NAMED_TRUNCATIONS: usize = 5;

#[derive(Clone, Default)]
pub(super) struct EndpointRow {
    callsites: Vec<Value>,
    affected_files: BTreeSet<String>,
    pub(super) total: usize,
}

impl EndpointRow {
    pub(super) fn push(&mut self, call: &FoundCall, url_match: &str, mismatch: bool) {
        self.total += 1;
        self.affected_files.insert(call.file.clone());
        self.callsites.push(json!({
            "client": call.client,
            "file": call.file,
            "line": call.line,
            "method": call.method.as_json(),
            "method_mismatch": mismatch,
            "match": url_match,
            "text": call.text
        }));
    }
}

/// One reason naming the contract rows whose callsites `per_item_limit` cut.
pub(super) fn truncation_reason(truncated: &[String], per_item: usize) -> Option<String> {
    let (named, rest) = truncated.split_at(truncated.len().min(NAMED_TRUNCATIONS));
    if named.is_empty() {
        return None;
    }
    let named = named.join(", ");
    let more = if rest.is_empty() {
        String::new()
    } else {
        format!(", and {} more contracts", rest.len())
    };
    Some(format!(
        "per_item_limit {per_item} dropped callsites of {named}{more}; raise per_item_limit"
    ))
}

/// A shown endpoint that no client call reaches, with where the backend
/// declares it, so the row is checkable without `response_detail: "full"`.
pub(super) fn unmatched_row(endpoint: &HttpEndpoint<'_>) -> Value {
    let span = endpoint.node.span.as_ref();
    json!({
        "key": key(endpoint),
        "transport": "http",
        "method": endpoint.method,
        "path": endpoint.route,
        "file": span.map(|span| span.file.replace('\\', "/")),
        "line": span.map(|span| span.start.line)
    })
}

pub(super) fn contract_row(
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
        "key": key(endpoint),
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

fn key(endpoint: &HttpEndpoint<'_>) -> String {
    format!("http:{}:{}", endpoint.method, endpoint.route)
}

#[cfg(test)]
mod tests {
    use super::truncation_reason;

    #[test]
    fn a_per_item_cut_names_the_contracts_it_shortened() {
        assert_eq!(truncation_reason(&[], 1), None);
        let one = truncation_reason(&["GET /a (3)".to_owned()], 1).unwrap();
        assert!(one.contains("per_item_limit 1") && one.contains("GET /a (3)"));
        let many = (0..7).map(|n| format!("GET /{n} (2)")).collect::<Vec<_>>();
        let reason = truncation_reason(&many, 1).unwrap();
        assert!(reason.contains("and 2 more contracts"), "{reason}");
        assert!(!reason.contains("GET /6"), "{reason}");
    }
}
