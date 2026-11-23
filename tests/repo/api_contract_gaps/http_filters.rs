//! fin-api regressions: filters and bounds choose the rows a trace shows,
//! never the endpoints a method mismatch or route precedence is decided
//! against; a `per_item_limit` cut is INCOMPLETE; unmatched endpoints are
//! listed and paged.

use super::{contract, lines, pair, trace};
use crate::support::GitFixture;
use blazingly_json::{Value, json};

/// The fin-api `contract` fixture: GET/POST /api/items, PUT/DELETE
/// /api/items/:id, GET /internal/stats/:id.
fn items_pair() -> (GitFixture, GitFixture) {
    let backend = GitFixture::new();
    backend.write(
        "src/server.js",
        "import express from 'express';\nconst app = express();\n\
function list(req, res) { return res.json([]); }\n\
function create(req, res) { return res.json({}); }\n\
function update(req, res) { return res.json({}); }\n\
function remove(req, res) { return res.json({}); }\n\
function internalStats(req, res) { return res.json({}); }\n\
app.get('/api/items', list);\n\
app.post('/api/items', create);\n\
app.put('/api/items/:id', update);\n\
app.delete('/api/items/:id', remove);\n\
app.get('/internal/stats/:id', internalStats);\n\
export default app;\n",
    );
    backend.commit("backend");
    let client = GitFixture::new();
    client.write(
        "src/api.js",
        "import axios from 'axios';\n\
export function listItems() { return axios.get('/api/items'); }\n\
export function createItem(body) { return axios.post('/api/items', body); }\n\
export function updateItem(id, body) { return axios.put('/api/items/' + id, body); }\n\
export function deleteItem(id) { return axios.delete(`/api/items/${id}`); }\n\
export function stats(id) { return axios.get(`${getServiceUrl()}/internal/stats/${id}`); }\n",
    );
    client.write(
        "src/wrapped.js",
        "import { httpClient } from './httpService.js';\n\
export function wrappedList() { return httpClient.get('/api/items'); }\n\
export function wrappedDelete(id) { return httpClient.del(`/api/items/${id}`); }\n",
    );
    client.commit("client");
    (backend, client)
}

fn assert_matched(report: &Value) {
    assert_eq!(report["http"]["totals"]["method_mismatches"], 0, "{report}");
    assert_eq!(report["verdict"]["code"], "MATCHED", "{report}");
}

/// fa-14, fa-03, fa-06: a method filter, a path filter, or `max_endpoints`
/// never turns a call that another endpoint of its path serves into a
/// mismatch.
#[test]
fn filters_and_bounds_do_not_manufacture_method_mismatches() {
    let (backend, client) = items_pair();
    assert_matched(&trace(&backend, &client, &json!({})).unwrap());

    let put = trace(&backend, &client, &json!({"method": "PUT"})).unwrap();
    assert_matched(&put);
    let row = contract(&put, "http:PUT:/api/items/:id").expect("PUT row");
    assert_eq!(lines(row), vec![4], "only the PUT call: {put}");
    assert_eq!(put["http"]["totals"]["callsites"], 1, "{put}");

    let delete = trace(
        &backend,
        &client,
        &json!({"method": "DELETE", "path": "/api/items/:id"}),
    )
    .unwrap();
    assert_matched(&delete);
    let row = contract(&delete, "http:DELETE:/api/items/:id").expect("DELETE row");
    assert_eq!(
        lines(row),
        vec![5, 3],
        "api.js:5 and wrapped.js:3: {delete}"
    );

    let capped = trace(&backend, &client, &json!({"max_endpoints": 2})).unwrap();
    assert_matched(&capped);
    assert_eq!(capped["status"], "INCOMPLETE", "{capped}");
}

/// A filter still reports a real mismatch: no endpoint of /api/orders
/// accepts PUT, so the PUT call stays a mismatch on the filtered GET row.
#[test]
fn a_filtered_trace_keeps_real_mismatches() {
    let (backend, client) = pair();
    let report = trace(
        &backend,
        &client,
        &json!({"method": "GET", "path": "/api/orders"}),
    )
    .unwrap();
    assert_eq!(report["http"]["totals"]["method_mismatches"], 1, "{report}");
    let get = contract(&report, "http:GET:/api/orders").expect("GET row");
    assert_eq!(lines(get), vec![3, 7], "{report}");
}

/// fa-05: a `per_item_limit` that drops callsites is INCOMPLETE with a reason.
#[test]
fn a_per_item_cut_is_incomplete_with_a_reason() {
    let (backend, client) = items_pair();
    let report = trace(&backend, &client, &json!({"per_item_limit": 1})).unwrap();
    let row = contract(&report, "http:GET:/api/items").expect("GET row");
    assert_eq!(row["callsites_truncated"], true, "{report}");
    assert_eq!(row["callsite_count"], 2, "{report}");
    assert_eq!(report["http"]["status"], "INCOMPLETE", "{report}");
    assert_eq!(report["status"], "INCOMPLETE", "{report}");
    let reasons = report["completeness"]["reasons"].to_string();
    assert!(reasons.contains("per_item_limit 1"), "{reasons}");
    assert!(reasons.contains("GET /api/items (2)"), "{reasons}");
}

fn users_pair() -> (GitFixture, GitFixture) {
    let backend = GitFixture::new();
    backend.write(
        "server.js",
        "import express from 'express'\nconst app = express()\n\
function h(req, res) { res.json({}) }\n\
app.get('/api/users/me', h)\n\
app.get('/api/users/:id', h)\n\
app.put('/api/users/:id', h)\n\
app.get('/api/orders/:id', h)\n",
    );
    backend.commit("backend");
    let client = GitFixture::new();
    client.write(
        "src/api.js",
        "import axios from 'axios'\n\
export const me = () => axios.get('/api/users/me')\n\
export const byId = (id) => axios.get(`/api/users/${id}`)\n\
export const putMe = () => axios.put('/api/users/me', {})\n\
export const order = () => axios.get('/api/orders/42')\n",
    );
    client.commit("client");
    (backend, client)
}

fn match_kinds(row: &Value) -> Vec<&str> {
    row["callsites"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|callsite| callsite["match"].as_str())
        .collect()
}

/// fa-01: a literal URL prefers the literal route the way routers do, and a
/// literal that fills a route parameter is `TEMPLATE_PARAM`, not
/// `EXACT_LITERAL`.
#[test]
fn literal_routes_win_and_parameter_matches_are_labelled() {
    let (backend, client) = users_pair();
    let report = trace(&backend, &client, &json!({})).unwrap();
    assert_matched(&report);
    let me = contract(&report, "http:GET:/api/users/me").expect("me row");
    assert_eq!(lines(me), vec![2], "{report}");
    assert_eq!(match_kinds(me), vec!["EXACT_LITERAL"], "{report}");
    let by_id = contract(&report, "http:GET:/api/users/:id").expect(":id row");
    assert_eq!(
        lines(by_id),
        vec![3],
        "/api/users/me is not also :id: {report}"
    );
    let put = contract(&report, "http:PUT:/api/users/:id").expect("PUT row");
    assert_eq!(lines(put), vec![4], "PUT falls through to :id: {report}");
    assert_eq!(match_kinds(put), vec!["TEMPLATE_PARAM"], "{report}");
    let order = contract(&report, "http:GET:/api/orders/:id").expect("order row");
    assert_eq!(match_kinds(order), vec!["TEMPLATE_PARAM"], "{report}");

    let filtered = trace(&backend, &client, &json!({"path": "/api/users/:id"})).unwrap();
    assert_matched(&filtered);
    let by_id = contract(&filtered, "http:GET:/api/users/:id").expect(":id row");
    assert_eq!(lines(by_id), vec![3], "{filtered}");
}

/// fb-02: unmatched endpoints are listed with method, path, and the declaring
/// file and line, and paged with the same cursor as the contract rows.
#[test]
fn unmatched_endpoints_are_listed_and_paged() {
    let backend = GitFixture::new();
    backend.write(
        "server.js",
        "function h(req, res) { res.json({}) }\n\
app.get('/api/alpha', h)\n\
app.get('/api/beta', h)\n\
app.get('/api/gamma', h)\n",
    );
    backend.commit("backend");
    let client = GitFixture::new();
    client.write("src/api.js", "fetch('/api/alpha')\n");
    client.commit("client");

    let report = trace(&backend, &client, &json!({})).unwrap();
    assert_eq!(report["unmatched_endpoints"], 2, "{report}");
    let rows = report["unmatched_endpoint_rows"].as_array().unwrap();
    assert_eq!(rows[0]["key"], "http:GET:/api/beta", "{report}");
    assert_eq!(rows[0]["method"], "GET", "{report}");
    assert_eq!(rows[0]["path"], "/api/beta", "{report}");
    assert_eq!(rows[0]["file"], "server.js", "{report}");
    assert_eq!(rows[0]["line"], 3, "{report}");
    assert_eq!(rows[1]["key"], "http:GET:/api/gamma", "{report}");
    assert!(report["http"].get("unmatched").is_none(), "{report}");

    let first = trace(&backend, &client, &json!({"page_size": 1})).unwrap();
    assert_eq!(
        first["unmatched_endpoint_rows"].as_array().unwrap().len(),
        1
    );
    assert_eq!(first["evidencePage"]["has_more"], true, "{first}");
    assert_eq!(first["evidencePage"]["next_cursor"], "v1:1", "{first}");
    let second = trace(
        &backend,
        &client,
        &json!({"page_size": 1, "cursor": "v1:1"}),
    )
    .unwrap();
    let rows = second["unmatched_endpoint_rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{second}");
    assert_eq!(rows[0]["key"], "http:GET:/api/gamma", "{second}");
    assert_eq!(second["evidencePage"]["has_more"], false, "{second}");
}
