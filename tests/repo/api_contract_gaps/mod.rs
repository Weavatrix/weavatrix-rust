//! `trace_api_contract` regressions: template URLs, segment matching, honest
//! bounds, a closed argument contract, exact filters, and inferred event
//! transports.

#[cfg(all(feature = "git", feature = "search"))]
mod http_bounds;
#[cfg(all(feature = "git", feature = "search"))]
mod http_filters;
#[cfg(all(feature = "git", feature = "search"))]
mod http_matching;
mod inferred_events;

#[cfg(all(feature = "git", feature = "search"))]
use crate::support::GitFixture;
#[cfg(all(feature = "git", feature = "search"))]
use blazingly_json::{Value, json};
#[cfg(all(feature = "git", feature = "search"))]
use weavatrix_rust::{Weavatrix, tools};

/// Express backend: GET and POST /api/orders, GET and DELETE
/// /api/orders/:id, GET /api/health.
#[cfg(all(feature = "git", feature = "search"))]
const BACKEND: &str = "import express from 'express'\n\
const app = express()\n\
function listOrders(req, res) { res.json([]) }\n\
function createOrder(req, res) { res.json(req.body) }\n\
function getOrder(req, res) { res.json({id: req.params.id}) }\n\
function deleteOrder(req, res) { res.json({}) }\n\
function health(req, res) { res.json({ok: true}) }\n\
app.get('/api/orders', listOrders)\n\
app.post('/api/orders', createOrder)\n\
app.get('/api/orders/:id', getOrder)\n\
app.delete('/api/orders/:id', deleteOrder)\n\
app.get('/api/health', health)\n";

/// One client call per line, numbered as the tests read them.
#[cfg(all(feature = "git", feature = "search"))]
const CLIENT: &str = "import axios from 'axios'\n\
const BASE = process.env.API_URL\n\
export const listPlain = () => fetch('/api/orders')\n\
export const createTemplateBase = (body) => fetch(`${BASE}/api/orders`, {method: 'POST', body})\n\
export const deleteTemplateParam = (id) => fetch(`/api/orders/${id}`, {method: 'DELETE'})\n\
export const getConcat = (id) => axios.get(BASE + '/api/orders/' + id)\n\
export const wrongMethod = () => axios.put('/api/orders')\n\
export const otherRoute = () => axios.get('/api/orders-archive')\n\
export const health = () => axios.get(`${BASE}/api/health`)\n\
export const remove = (id) => httpClient.del(\n\
    `${BASE}/api/orders/${encodeURIComponent(id)}`,\n\
    {timeout: 5},\n\
)\n";

#[cfg(all(feature = "git", feature = "search"))]
fn pair() -> (GitFixture, GitFixture) {
    let backend = GitFixture::new();
    backend.write("server.js", BACKEND);
    backend.commit("backend");
    let client = GitFixture::new();
    client.write("src/api.js", CLIENT);
    client.commit("client");
    (backend, client)
}

#[cfg(all(feature = "git", feature = "search"))]
fn trace(backend: &GitFixture, client: &GitFixture, extra: &Value) -> Result<Value, String> {
    let mut args = json!({
        "backend": backend.root,
        "clients": [client.root],
        "transport": "http"
    });
    if let (Some(target), Some(source)) = (args.as_object_mut(), extra.as_object()) {
        for (key, value) in source {
            target.insert(key.clone(), value.clone());
        }
    }
    let mut engine = Weavatrix::open(&backend.root).unwrap();
    tools::call(&mut engine, "trace_api_contract", args)
}

/// The contract row with this key, from the evidence page.
#[cfg(all(feature = "git", feature = "search"))]
fn contract<'a>(report: &'a Value, key: &str) -> Option<&'a Value> {
    report["http"]["contracts"]
        .as_array()?
        .iter()
        .find(|row| row["key"] == key)
}

#[cfg(all(feature = "git", feature = "search"))]
fn lines(row: &Value) -> Vec<u64> {
    row["callsites"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|callsite| callsite["line"].as_u64())
        .collect()
}
