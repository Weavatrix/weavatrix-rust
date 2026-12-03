use super::handlers::{labels, trace};
use crate::tool_fixture::Fixture;
use blazingly_json::json;
use weavatrix_rust::Weavatrix;

#[test]
fn method_entries_bind_their_own_callbacks_and_share_the_binding_with_api_trace() {
    let backend = Fixture::new();
    backend.write(
        "src/routes.js",
        "import handlers from './handlers.js';\n\
         const timeout = (handler) => (req, server) => { server.timeout(req, 10); return handler(req); };\n\
         const opaque = (handler) => () => null;\n\
         function unrelated() {}\n\
         const routes = () => ({\n\
           '/items/:id': {\n\
             GET: handlers.read,\n\
             PUT: timeout(handlers.update),\n\
             POST: opaque(handlers.read),\n\
             DELETE: handlers.privateHandler,\n\
           },\n\
           '/other': { GET: unrelated },\n\
         });\n\
         Bun.serve({routes: routes()});\n",
    );
    backend.write(
        "src/handlers.js",
        "import { save, load } from './db.js';\n\
         const handle = (fn, context) => async (req) => { try { return await fn(req); } catch {} };\n\
         const updateItem = handle(async (req) => { return save(req); }, 'update');\n\
         function read(req) { return load(req); }\n\
         function privateHandler() {}\n\
         export default {read, update: updateItem};\n",
    );
    backend.write(
        "src/db.js",
        "export function save() {}\nexport function load() {}\n",
    );
    let mut engine = Weavatrix::open(&backend.root).unwrap();
    let put = trace(
        &mut engine,
        json!({"path": "/items/:id", "method": "PUT", "handler_file": "src/handlers.js"}),
    );
    assert_eq!(put["state"], "COMPLETE", "{put}");
    assert_eq!(put["handler"]["resolution"], "route_table_binding", "{put}");
    assert!(labels(&put).contains(&"updateItem"), "{put}");
    assert!(labels(&put).contains(&"save"), "{put}");
    for label in ["routes", "unrelated", "load", "read"] {
        assert!(!labels(&put).contains(&label), "{put}");
    }
    assert!(
        put["edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|edge| edge["kind"] == "handled_by")
    );
    let get = trace(&mut engine, json!({"path": "/items/:id", "method": "GET"}));
    assert!(labels(&get).contains(&"load"), "{get}");
    assert!(!labels(&get).contains(&"save"), "{get}");
    for method in ["POST", "DELETE"] {
        let unknown = trace(&mut engine, json!({"path": "/items/:id", "method": method}));
        assert_eq!(unknown["state"], "INCOMPLETE", "{unknown}");
        assert_eq!(unknown["handler"]["resolution"], "unresolved", "{unknown}");
        assert!(!labels(&unknown).contains(&"read"), "{unknown}");
    }

    #[cfg(feature = "search")]
    {
        let client = Fixture::new();
        client.write("web.js", "fetch('/items/42', {method: 'PUT'});\n");
        let api = weavatrix_rust::tools::call(
            &mut engine,
            "trace_api_contract",
            json!({
                "backend": backend.root, "clients": [client.root], "transport": "http",
                "method": "PUT", "path": "/items/:id", "changed_files": ["src/handlers.js"]
            }),
        )
        .unwrap();
        assert_eq!(api["matches_total"], 1, "{api}");
    }
}
