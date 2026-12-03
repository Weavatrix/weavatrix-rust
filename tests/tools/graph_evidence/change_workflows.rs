use crate::language_fixture::Fixture;
use crate::support::GitFixture;
use blazingly_json::{Value, json};
use weavatrix_rust::{Weavatrix, tools};

fn fixture() -> GitFixture {
    let fixture = GitFixture::new();
    fixture.write(
        "src/service.js",
        "export function save() { return 'old'; }\n",
    );
    fixture.write(
        "src/server.js",
        r"
import { save } from './service.js';
function update() { return save(); }
function other() { return null; }
export const buildRoutes = () => ({
    '/items/:id': {PUT: update, GET: other},
    '/items/:id/sibling': {PUT: other},
    '/reserved/:id': {PUT: update},
    '/reserved/admin': {PUT: other},
    '/fixed': {PUT: update},
})
export const start = ({port, hostname}) => Bun.serve({port, hostname, routes: buildRoutes()});
",
    );
    fixture.write(
        "tests/harness.js",
        r"
let server;
let baseUrl = '';
const boot = async () => {
    const {start} = await import('../src/server.js');
    server = start({port: 0, hostname: '127.0.0.1'});
    baseUrl = String(server.url).replace(/\/$/, '');
};
const raw = async (method, path, body) => {
    const init = {method, headers: {}};
    if (body) init.body = JSON.stringify(body);
    return fetch(`${baseUrl}${path}`, init);
};
const request = async (method, path, body) => {
    return await raw(method, path, body);
};
const send = (method, path) => request(method, path, {});
const fake = (method, path) => ({method, path});
export default {boot, send, fake};
",
    );
    fixture.write(
        "tests/actions.js",
        r"
import http from './harness.js';
const ROOT = '/items';
const put = (id) => http.send('PUT', `${ROOT}/${id}`);
const get = (id) => http.send('GET', `${ROOT}/${id}`);
const sibling = (id) => http.send('PUT', `${ROOT}/${id}/sibling`);
const destination = (url) => http.send('PUT', url);
const fake = (id) => http.fake('PUT', `${ROOT}/${id}`);
export default {put, get, sibling, destination, fake};
",
    );
    for (name, content) in [
        ("real", "actions.put(record.id)"),
        ("wrong-verb", "actions.get(record.id)"),
        ("wrong-route", "actions.sibling(record.id)"),
        ("dynamic-url", "actions.destination(process.env.FULL_URL)"),
        ("fake", "actions.fake(record.id)"),
        (
            "shadowed-route",
            "fetch(`http://127.0.0.1:8123/reserved/${record.id}`, {method: 'PUT'})",
        ),
        (
            "unused-function",
            "function unused() { fetch('http://127.0.0.1:8123/fixed', {method: 'PUT'}); }",
        ),
        (
            "rebound-method",
            "const options = {method: 'PUT'}; options.method = 'GET'; fetch('http://127.0.0.1:8123/fixed', options)",
        ),
        (
            "external",
            "fetch('https://external.example/items/a', {method: 'PUT'})",
        ),
        ("relative", "fetch('/fixed', {method: 'PUT'})"),
        (
            "literal",
            "fetch('http://127.0.0.1:8123/fixed', {method: 'PUT'})",
        ),
    ] {
        fixture.write(&format!("tests/{name}.e2e.js"), &format!(
            "import {{it, beforeAll}} from 'bun:test';\nimport actions from './actions.js';\nimport http from './harness.js';\nbeforeAll(() => http.boot());\nit('case', async () => {{ const record = {{id: 'item'}}; {content}; }});\n"
        ));
    }
    fixture.commit("baseline");
    fixture.write(
        "src/service.js",
        "export function save() { return 'new'; }\n",
    );
    fixture.commit("changed service");
    fixture
}

fn tests(report: &Value) -> Vec<&str> {
    report["tests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["path"].as_str().unwrap())
        .collect()
}

#[test]
fn exact_http_routes_reach_changed_symbols_through_helpers_and_also_work_in_verified_change() {
    let fixture = fixture();
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let revs = json!({"detail":"plan", "base_ref":"HEAD~1", "head_ref":"HEAD"});
    let report = tools::call(&mut engine, "select_tests", revs).unwrap();
    let mut paths = tests(&report);
    paths.sort_unstable();
    assert_eq!(
        paths,
        ["tests/literal.e2e.js", "tests/real.e2e.js"],
        "{report}"
    );
    assert_eq!(report["unconfirmed_symbols_total"], 0, "{report}");
    let real = report["tests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["path"] == "tests/real.e2e.js")
        .unwrap();
    assert_eq!(real["reason"], "symbol_http_path", "{real}");
    let proof = &real["http_witnesses"][0];
    assert_eq!(proof["method"], "PUT", "{proof}");
    assert_eq!(proof["route"], "/items/:id", "{proof}");
    assert_eq!(proof["registration"]["file"], "src/server.js", "{proof}");
    assert_eq!(proof["client"][0]["line"], 5, "{proof}");
    assert_eq!(proof["client"][4]["call"], "fetch", "{proof}");
    assert_eq!(
        proof["reaches"][0]["via"],
        json!(["update", "save"]),
        "{proof}"
    );
    let verified = tools::call(
        &mut engine,
        "verified_change",
        json!({
            "task":"inspect changed service", "base_ref":"HEAD~1", "head_ref":"HEAD"
        }),
    )
    .unwrap();
    assert_eq!(verified["tests"]["selection"]["tests"], report["tests"]);
    assert_eq!(
        verified["tests"]["selection"]["unconfirmed_symbols_total"],
        0
    );
}

#[test]
fn immutable_http_witness_reads_the_committed_helper_and_ignores_the_worktree() {
    let fixture = fixture();
    fixture.write(
        "tests/actions.js",
        r"
import http from './harness.js';
const put = (id) => http.send('GET', `/items/${id}`);
export default {put};
",
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let committed = tools::call(
        &mut engine,
        "select_tests",
        json!({
            "detail":"plan", "base_ref":"HEAD~1", "head_ref":"HEAD", "files":["src/service.js"]
        }),
    )
    .unwrap();
    assert!(
        tests(&committed).contains(&"tests/real.e2e.js"),
        "{committed}"
    );
    let worktree = tools::call(
        &mut engine,
        "select_tests",
        json!({
            "detail":"plan", "base_ref":"HEAD~1", "files":["src/service.js"]
        }),
    )
    .unwrap();
    assert!(
        !tests(&worktree).contains(&"tests/real.e2e.js"),
        "{worktree}"
    );
    assert!(
        tests(&worktree).contains(&"tests/literal.e2e.js"),
        "{worktree}"
    );
}

#[test]
fn change_impact_budget_keeps_the_edit_and_production_caller_with_evidence() {
    use std::fmt::Write;

    let fixture = Fixture::new();
    fixture.write("src/subject.js", "export function subject() { return 1; }");
    for (path, import) in [
        ("src/callers.js", "./subject.js"),
        ("tests/callers.test.js", "../src/subject.js"),
    ] {
        let mut source = format!("import {{subject}} from '{import}';\n");
        for index in 0..30 {
            writeln!(
                source,
                "export function caller{index}() {{ return subject(); }}"
            )
            .unwrap();
        }
        fixture.write(path, &source);
    }
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let args = json!({"files":["src/subject.js"], "max_nodes":80, "max_changed_symbols":20});
    let full = tools::call(&mut engine, "change_impact", args.clone()).unwrap();
    let mut budgeted = args.clone();
    budgeted["token_budget"] = json!(1100);
    let compact = tools::call(&mut engine, "change_impact", budgeted.clone()).unwrap();
    assert_eq!(compact["token_budget"]["applied"], true, "{compact}");
    assert_eq!(compact["token_budget"]["fit"], true, "{compact}");
    assert!(
        compact["token_budget"]["estimated_tokens"]
            .as_u64()
            .unwrap()
            <= 1100
    );
    assert_eq!(compact["changed_symbols"], full["changed_symbols"]);
    assert_eq!(compact["change_counts"], full["change_counts"]);
    assert_eq!(
        compact["impacted_nodes_total"],
        full["impacted_nodes"].as_array().unwrap().len()
    );
    assert_eq!(compact["impacted_nodes_truncated"], true);
    let nodes = compact["impacted_nodes"].as_array().unwrap();
    assert!(
        nodes
            .iter()
            .any(|node| node["span"]["file"] == "src/callers.js")
    );
    assert!(
        nodes
            .iter()
            .all(|node| node["span"]["file"] != "tests/callers.test.js")
    );
    let witness = compact["impact_witnesses"].as_array().unwrap();
    assert!(!witness.is_empty(), "{compact}");
    for row in witness {
        assert!(
            nodes.iter().any(|node| node["id"] == row["node_id"]),
            "{row}"
        );
    }
    budgeted["response_detail"] = json!("full");
    let with_full_rows = tools::call(&mut engine, "change_impact", budgeted).unwrap();
    assert_eq!(with_full_rows["token_budget"]["fit"], true);
    assert!(with_full_rows["impact_witnesses"][0]["node"]["id"].is_string());
    let mut tiny = args;
    tiny["token_budget"] = json!(1);
    assert!(
        tools::call(&mut engine, "change_impact", tiny)
            .unwrap_err()
            .contains("token_budget")
    );
}
