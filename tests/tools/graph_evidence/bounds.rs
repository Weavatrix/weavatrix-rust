//! Bounded defaults: cut evidence is counted, listed only on request, and a
//! capped list is never reported as the whole answer.

use crate::language_fixture::Fixture;
use blazingly_json::{Value, json};
use weavatrix_rust::{ParallelEngine, Weavatrix, tools};

/// `src/hub.js` defines three functions; each of `src/use_0.js`..`use_5.js`
/// calls one of them.
fn fan_in() -> Fixture {
    let fixture = Fixture::new();
    fixture.write(
        "src/hub.js",
        "export function one() { return 1; }\nexport function two() { return 2; }\nexport function three() { return 3; }\n",
    );
    for (index, callee) in ["one", "two", "three", "one", "two", "three"]
        .iter()
        .enumerate()
    {
        fixture.write(
            &format!("src/use_{index}.js"),
            &format!(
                "import {{ {callee} }} from './hub.js';\nexport function use{index}() {{ return {callee}(); }}\n"
            ),
        );
    }
    fixture
}

fn call(engine: &mut Weavatrix, name: &str, args: Value) -> Value {
    tools::call(engine, name, args).unwrap_or_else(|error| panic!("{name}: {error}"))
}

#[test]
fn the_frontier_is_counted_by_default_and_listed_by_id_on_request() {
    let fixture = fan_in();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let args = json!({"seed_files": ["src/hub.js"], "depth": 2, "max_nodes": 1});
    let quiet = call(&mut engine, "query_graph", args.clone());
    assert!(quiet.get("frontier").is_none(), "{quiet}");
    let cut = quiet["omitted"]["count"].as_u64().unwrap();
    assert!(cut > 0, "{quiet}");
    assert_eq!(quiet["omitted"]["listed"], 0);
    assert_eq!(quiet["evidence_completeness"], "INCOMPLETE");

    let mut listed_args = args;
    listed_args["include_frontier"] = json!(true);
    let listed = call(&mut engine, "query_graph", listed_args);
    let frontier = listed["frontier"].as_array().unwrap();
    assert_eq!(frontier.len() as u64, cut.min(200), "{listed}");
    assert_eq!(listed["omitted"]["listed"], frontier.len());
    for hop in frontier {
        assert!(
            hop["from"].as_str().is_some_and(|id| id.contains(':')),
            "{hop}"
        );
        assert!(hop["to"].as_str().is_some(), "{hop}");
        assert!(hop["relation"].as_str().is_some(), "{hop}");
    }
}

#[test]
fn seeds_never_spend_max_nodes() {
    let fixture = fan_in();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let walk = call(
        &mut engine,
        "query_graph",
        json!({"seed_files": ["src/hub.js"], "depth": 1, "max_nodes": 2}),
    );
    let beyond_seeds = walk["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["distance"] != 0)
        .count();
    assert_eq!(beyond_seeds, 2, "{walk}");

    // Every declaration of a path seed is a seed; a small cap still returns
    // dependents instead of being spent on the file's own symbols.
    let dependents = call(
        &mut engine,
        "get_dependents",
        json!({"path": "src/hub.js", "max_nodes": 2}),
    );
    assert_eq!(
        dependents["dependents"].as_array().unwrap().len(),
        2,
        "{dependents}"
    );
    assert!(
        dependents["seed_count"].as_u64().unwrap() >= 4,
        "{dependents}"
    );
    assert!(dependents.get("seeds").is_none(), "{dependents}");
    assert!(dependents.get("frontier").is_none(), "{dependents}");
    assert_eq!(dependents["truncated"], true);

    let seeded = call(
        &mut engine,
        "get_dependents",
        json!({"path": "src/hub.js", "max_nodes": 2, "include_seeds": true}),
    );
    assert_eq!(
        seeded["seeds"].as_array().unwrap().len() as u64,
        seeded["seed_count"].as_u64().unwrap()
    );
}

#[test]
fn token_budget_cuts_bookkeeping_first_and_measures_the_whole_answer() {
    let fixture = fan_in();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let mut args = json!({
        "seed_files": ["src/hub.js"],
        "depth": 2,
        "max_nodes": 1,
        "include_frontier": true
    });
    let whole = call(&mut engine, "query_graph", args.clone());
    let count = |report: &Value, key: &str| report[key].as_array().map_or(0, Vec::len);
    assert!(count(&whole, "frontier") > 0, "{whole}");
    args["token_budget"] = json!(600);
    let report = call(&mut engine, "query_graph", args.clone());
    // Evidence is trimmed only after the whole frontier is gone.
    if count(&report, "frontier") > 0 {
        assert_eq!(count(&report, "edges"), count(&whole, "edges"), "{report}");
    }
    if count(&report, "edges") < count(&whole, "edges") {
        assert_eq!(count(&report, "frontier"), 0, "{report}");
    }
    assert!(count(&report, "nodes") > 0, "{report}");
    let bytes = blazingly_json::to_vec(&report).unwrap().len();
    let estimated = report["token_budget"]["estimated_tokens"].as_u64().unwrap();
    assert_eq!(estimated, bytes.div_ceil(4) as u64, "{report}");
    assert_eq!(report["token_budget"]["fit"], estimated <= 600);
    assert_eq!(report["token_budget"]["fit"], true, "{report}");

    // The reserve is the attached repository_context and the receipt as
    // measured: a budget misses only once nothing trimmable is left.
    for budget in (150..=1_200).step_by(25) {
        args["token_budget"] = json!(budget);
        let report = call(&mut engine, "query_graph", args.clone());
        let left = ["frontier", "alternatives", "edges", "nodes"]
            .iter()
            .map(|key| count(&report, key))
            .sum::<usize>();
        assert!(
            report["token_budget"]["fit"] == true || left == 0,
            "budget {budget}: {report}"
        );
    }
}

#[test]
fn list_endpoints_pages_by_default_and_the_cursor_reaches_the_rest() {
    let fixture = Fixture::new();
    let routes = std::iter::once("function handler() { return 1; }\n".to_owned())
        .chain((0..120).map(|index| format!("router.get('/r/{index:03}', handler);\n")))
        .collect::<String>();
    fixture.write("src/routes.js", &routes);
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let first = call(&mut engine, "list_endpoints", json!({}));
    assert_eq!(first["endpoints_total"], 120, "{first}");
    assert_eq!(first["returned"], 100);
    assert_eq!(first["has_more"], true);
    assert_eq!(first["truncated"], true);
    let cursor = first["next_cursor"].as_str().unwrap().to_owned();
    let rest = call(&mut engine, "list_endpoints", json!({"cursor": cursor}));
    assert_eq!(rest["returned"], 20, "{rest}");
    assert_eq!(rest["has_more"], false);
    assert!(rest["next_cursor"].is_null());
    assert_eq!(rest["endpoints"][0]["label"], "GET /r/100");
}

#[test]
fn trace_endpoint_rows_are_compact_unless_full_detail_is_asked_for() {
    let fixture = Fixture::new();
    fixture.write(
        "src/server.js",
        "import { save } from './db.js';\nexport function create(req) { return save(req); }\nrouter.post('/api/items', create);\n",
    );
    fixture.write("src/db.js", "export function save(body) { return body; }\n");
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let args = json!({"path": "/api/items", "method": "POST"});
    let compact = call(&mut engine, "trace_endpoint", args.clone());
    assert_eq!(compact["state"], "COMPLETE", "{compact}");
    let nodes = compact["nodes"].as_array().unwrap();
    assert!(!nodes.is_empty());
    assert!(
        nodes.iter().all(|node| node.get("attributes").is_none()),
        "{compact}"
    );
    let edges = compact["edges"].as_array().unwrap();
    assert!(
        edges.iter().all(|edge| edge.get("provenance").is_none()),
        "{compact}"
    );
    let mut full_args = args;
    full_args["response_detail"] = json!("full");
    let full = call(&mut engine, "trace_endpoint", full_args);
    assert!(
        full["edges"]
            .as_array()
            .unwrap()
            .iter()
            .all(|edge| edge.get("provenance").is_some()),
        "{full}"
    );
}

#[test]
fn repository_context_prints_one_root_and_a_bare_folder_name_is_accepted() {
    let fixture = fan_in();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let stats = call(&mut engine, "graph_stats", json!({}));
    let root = stats["repository_context"]["root"].as_str().unwrap();
    assert!(
        !root.starts_with(r"\\?\") && !root.starts_with("//?/"),
        "{root}"
    );
    assert!(!root.contains('\\'), "{root}");
    assert!(stats.get("repository").is_none(), "{stats}");
    assert!(
        stats["freshness"].get("source_revision").is_none(),
        "{stats}"
    );
    assert!(stats["revision"].is_string(), "{stats}");
    assert!(
        stats["repository_context"].get("scan_revision").is_none(),
        "the revision graph_stats prints is not repeated: {stats}"
    );
    // Errors and other answers print the root the same way.
    let refused = tools::call(
        &mut engine,
        "graph_stats",
        json!({"expected_repository": "somewhere-else"}),
    )
    .unwrap_err();
    assert!(
        refused.contains(&format!("active repository is {root},")),
        "{refused}"
    );
    let build = call(&mut engine, "build_graph", json!({}));
    assert_eq!(build["analysis_identity"]["repository"], root, "{build}");

    let folder = fixture
        .root
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let parallel = ParallelEngine::open(&fixture.root, false).unwrap();
    let named = parallel
        .call("graph_stats", json!({"expected_repository": folder}))
        .unwrap();
    assert_eq!(named["repository_context"]["root"], root);
    assert!(
        parallel
            .call(
                "graph_stats",
                json!({"expected_repository": "somewhere-else"})
            )
            .is_err()
    );
    let log = parallel
        .call("list_known_repos", json!({"max_results": 1}))
        .unwrap();
    assert_eq!(log["recent_requests"].as_array().unwrap().len(), 1, "{log}");
    assert_eq!(log["recent_requests_total"], 2);
    assert_eq!(log["recent_requests_truncated"], true);
    assert_eq!(log["recent_requests"][0]["repository"], ".");
}
