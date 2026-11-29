//! The walk starts at the handler the route registration names, not at the
//! file that registers it.

use crate::tool_fixture::Fixture;
use blazingly_json::{Value, json};
use weavatrix_rust::{Weavatrix, tools};

pub(super) fn api_fixture() -> Fixture {
    let fixture = Fixture::new();
    fixture.write(
        "src/server.js",
        "import express from 'express';\n\
         import { requireAuth } from './middleware.js';\n\
         import { createOrder } from './orders.js';\n\
         import { listItems, unrelated } from './handlers.js';\n\
         import { findAll } from './repo.js';\n\
         import adminRouter from './routes/admin.js';\n\
         const app = express();\n\
         const router = express.Router();\n\
         function health() { return 'ok'; }\n\
         router.get('/api/health', health);\n\
         router.post('/api/orders', requireAuth, createOrder);\n\
         app.get('/api/items', listItems);\n\
         app.get('/api/inline', (req, res) => {\n\
           return res.json(findAll());\n\
         });\n\
         app.use('/admin', requireAuth, adminRouter);\n\
         export default app;\n",
    );
    fixture.write(
        "src/handlers.js",
        "import { findAll } from './repo.js';\n\
         export function listItems(req, res) {\n  return res.json(findAll());\n}\n\
         export function unrelated() { return 42; }\n",
    );
    fixture.write(
        "src/orders.js",
        "import { requireAuth } from './middleware.js';\n\
         import { saveOrder } from './db.js';\n\
         export function createOrder(req) {\n  requireAuth(req);\n  return saveOrder(req.body);\n}\n",
    );
    fixture.write(
        "src/middleware.js",
        "export function requireAuth(req) {\n  return Boolean(req.user);\n}\n",
    );
    fixture.write(
        "src/repo.js",
        "import { query } from './db.js';\nexport function findAll() {\n  return query('items');\n}\n",
    );
    fixture.write(
        "src/db.js",
        "export function saveOrder(body) { return body; }\nexport function query(sql) { return [sql]; }\n",
    );
    fixture.write(
        "src/routes/admin.js",
        "import express from 'express';\n\
         import { deleteUser } from '../users.js';\n\
         const router = express.Router();\n\
         router.delete('/users/:id', deleteUser);\n\
         export default router;\n",
    );
    fixture.write(
        "src/users.js",
        "import { query } from './db.js';\n\
         export function deleteUser(req, res) {\n  return res.json(query('delete'));\n}\n",
    );
    fixture.write(
        "py/main.py",
        "from fastapi import FastAPI\n\napp = FastAPI()\n\n\ndef load():\n    return {}\n\n\n\
         @app.get(\"/py/items\")\ndef py_items():\n    return load()\n",
    );
    fixture.write(
        "rs/routes.rs",
        "use axum::{routing::get, Router};\n\n\
         mod service {\n    pub fn load_user(id: u64) -> u64 {\n        id\n    }\n}\n\n\
         async fn get_user(id: u64) -> u64 {\n    service::load_user(id)\n}\n\n\
         async fn update_user(id: u64) -> u64 {\n    id\n}\n\n\
         pub fn app() -> Router {\n    Router::new().route(\"/rs/users/:id\", get(get_user).post(update_user))\n}\n",
    );
    fixture
}

pub(super) fn trace(engine: &mut Weavatrix, args: Value) -> Value {
    tools::call(engine, "trace_endpoint", args).unwrap()
}

pub(super) fn labels(report: &Value) -> Vec<&str> {
    report["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|node| node["label"].as_str())
        .collect()
}

fn handler_ids(report: &Value) -> Vec<&str> {
    report["handler"]["ids"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

#[test]
fn express_route_walks_from_the_named_handler() {
    let fixture = api_fixture();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = trace(&mut engine, json!({"path": "/api/items", "method": "GET"}));
    assert_eq!(report["state"], "COMPLETE", "{report}");
    assert_eq!(
        report["handler"]["resolution"], "named_reference",
        "{report}"
    );
    assert_eq!(
        labels(&report),
        ["GET /api/items", "listItems", "findAll", "query"],
        "{report}"
    );
}

#[test]
fn capped_walk_ranks_handler_and_direct_callees_first() {
    let fixture = api_fixture();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let full = trace(
        &mut engine,
        json!({"path": "/api/orders", "method": "POST"}),
    );
    assert_eq!(
        labels(&full),
        [
            "POST /api/orders",
            "createOrder",
            "requireAuth",
            "saveOrder"
        ],
        "{full}"
    );
    assert_eq!(
        full["handler"]["middleware"].as_array().map(Vec::len),
        Some(1)
    );
    let capped = trace(
        &mut engine,
        json!({"path": "/api/orders", "method": "POST", "max_nodes": 3}),
    );
    assert_eq!(capped["state"], "INCOMPLETE", "{capped}");
    assert_eq!(
        labels(&capped),
        ["POST /api/orders", "createOrder", "requireAuth"],
        "{capped}"
    );
    assert_eq!(capped["omitted_count"], 1, "{capped}");
}

#[test]
fn inline_arrow_handler_is_traced_through_its_calls() {
    let fixture = api_fixture();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = trace(&mut engine, json!({"path": "/api/inline", "method": "GET"}));
    assert_eq!(
        report["handler"]["resolution"], "inline_function",
        "{report}"
    );
    assert_eq!(
        labels(&report),
        ["GET /api/inline", "findAll", "query"],
        "{report}"
    );
}

#[test]
fn fastapi_decorator_resolves_the_decorated_function() {
    let fixture = api_fixture();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = trace(&mut engine, json!({"path": "/py/items", "method": "GET"}));
    assert_eq!(
        report["handler"]["resolution"], "exposing_symbol",
        "{report}"
    );
    assert_eq!(
        labels(&report),
        ["GET /py/items", "py_items", "load"],
        "{report}"
    );
    assert!(
        handler_ids(&report)
            .iter()
            .any(|id| id.contains("py_items")),
        "{report}"
    );
}

#[cfg(feature = "lang-rust")]
#[test]
fn axum_route_resolves_the_handler_of_each_method() {
    let fixture = api_fixture();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let get = trace(
        &mut engine,
        json!({"path": "/rs/users/:id", "method": "GET"}),
    );
    assert_eq!(
        labels(&get),
        ["GET /rs/users/:id", "get_user", "load_user"],
        "{get}"
    );
    let post = trace(
        &mut engine,
        json!({"path": "/rs/users/:id", "method": "POST"}),
    );
    assert_eq!(
        labels(&post),
        ["POST /rs/users/:id", "update_user"],
        "{post}"
    );
}

#[test]
fn router_mounted_behind_middleware_resolves_by_its_full_url() {
    let fixture = api_fixture();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = trace(
        &mut engine,
        json!({"path": "/admin/users/:id", "method": "DELETE"}),
    );
    assert_eq!(report["state"], "COMPLETE", "{report}");
    assert_eq!(
        labels(&report),
        ["DELETE /admin/users/:id", "deleteUser", "query"],
        "{report}"
    );
}
