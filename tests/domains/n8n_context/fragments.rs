//! `n8n_context` fragments on exports written the way the n8n editor writes
//! them: `parameters` first, then `id`, `name`, `type`; a Code node's program
//! as one escaped string; pretty-printed, minified, or with CRLF line ends.

use crate::n8n_support::{Fixture, dump};
use blazingly_json::{Value, json};
use weavatrix_rust::{Weavatrix, tools};

const PRETTY: &str = include_str!("../../fixtures/n8n/real-export/invoice-mailer.json");
const MINIFIED: &str = include_str!("../../fixtures/n8n/real-export/invoice-mailer.min.json");
const NODES: &[&str] = &[
    "Webhook",
    "Load Customer",
    "Build Batch",
    "Set Fields",
    "Call Send Mail",
    "Last Node",
    "Get Token",
];

fn engine_with(text: &str) -> (Fixture, Weavatrix) {
    let fixture = Fixture::empty();
    fixture.write("workflows/invoice-mailer.json", text);
    let engine = Weavatrix::open(&fixture.root).unwrap();
    (fixture, engine)
}

fn context(engine: &mut Weavatrix, label: &str) -> Value {
    tools::call(engine, "n8n_context", json!({"label": label})).unwrap()
}

fn fragment(engine: &mut Weavatrix, label: &str) -> Value {
    let answer = context(engine, label);
    let fragments = answer["fragments"].as_array().unwrap();
    assert_eq!(fragments.len(), 1, "{label}: {}", dump(&answer));
    assert_eq!(fragments[0]["path"], "workflows/invoice-mailer.json");
    fragments[0].clone()
}

/// Every shown row of the object, joined; the omitted-lines marker has no text.
fn text(fragment: &Value) -> String {
    let rows = fragment["lines"].as_array().unwrap();
    rows.iter()
        .filter_map(|row| row["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The 1-based first and last line of the node object whose name is `label`.
fn object_lines(file: &str, label: &str) -> (u64, u64) {
    let lines = file.lines().collect::<Vec<_>>();
    let named = lines
        .iter()
        .position(|line| line.trim() == format!("\"name\": \"{label}\","))
        .unwrap();
    let first = (0..named).rev().find(|at| lines[*at] == "    {").unwrap();
    let last = (named..lines.len())
        .find(|at| lines[*at].starts_with("    }"))
        .unwrap();
    (first as u64 + 1, last as u64 + 1)
}

fn assert_only_own_node(fragment: &Value, label: &str) {
    let shown = text(fragment);
    assert!(
        shown.contains(&format!("\"name\": \"{label}\""))
            || shown.contains(&format!("\"name\":\"{label}\"")),
        "{label}: {shown}"
    );
    assert_eq!(fragment["node"]["name"], label, "{}", dump(fragment));
    for other in NODES.iter().filter(|other| **other != label) {
        assert!(
            !shown.contains(&format!("\"name\": \"{other}\""))
                && !shown.contains(&format!("\"name\":\"{other}\"")),
            "{label} shows the lines of {other}: {shown}"
        );
    }
}

#[test]
fn a_pretty_node_fragment_is_its_own_object_span() {
    let (_fixture, mut engine) = engine_with(PRETTY);
    for label in NODES {
        let shown = fragment(&mut engine, label);
        let (first, last) = object_lines(PRETTY, label);
        assert_eq!(shown["start_line"], first, "{label}: {}", dump(&shown));
        assert_eq!(shown["end_line"], last, "{label}: {}", dump(&shown));
        let rows = shown["lines"].as_array().unwrap();
        assert_eq!(rows[0]["line"], first);
        assert_eq!(rows[0]["text"].as_str().unwrap().trim(), "{");
        assert_eq!(rows.last().unwrap()["text"].as_str().unwrap().trim(), "}");
        assert_only_own_node(&shown, label);
    }
}

#[test]
fn parameters_written_before_the_name_are_in_the_fragment() {
    let (_fixture, mut engine) = engine_with(PRETTY);
    let set = fragment(&mut engine, "Set Fields");
    let shown = text(&set);
    assert!(shown.contains("={{ $json.email }}"), "{shown}");
    assert!(
        shown.contains("$('Load Customer').item.json.owner"),
        "{shown}"
    );
    let call = text(&fragment(&mut engine, "Call Send Mail"));
    assert!(call.contains("\"__rl\": true"), "{call}");
    assert!(call.contains("\"value\": \"wfSendMail01\""), "{call}");
    let last = text(&fragment(&mut engine, "Last Node"));
    assert!(last.contains("return $input.all();"), "{last}");
}

#[test]
fn a_code_node_shows_its_program_by_line_and_keeps_its_identity() {
    let (_fixture, mut engine) = engine_with(PRETTY);
    let build = fragment(&mut engine, "Build Batch");
    let shown = text(&build);
    assert!(shown.contains("\"jsCode\": \"// Normalise"), "{shown}");
    assert!(
        shown.contains("\"type\": \"n8n-nodes-base.code\""),
        "{shown}"
    );
    assert!(shown.len() < 1500, "{} bytes: {shown}", shown.len());
    let omitted = build["shortened"].as_array().unwrap();
    assert_eq!(omitted[0]["key"], "jsCode");
    assert!(omitted[0]["chars_omitted"].as_u64().unwrap() > 1000);
    assert!(
        shown.contains("chars]\""),
        "the cut is marked inside the string"
    );
    let code = &build["code"];
    assert_eq!(code["parameter"], "jsCode");
    assert_eq!(code["total_lines"], 73);
    assert_eq!(
        code["start_line"],
        build["start_line"].as_u64().unwrap() + 2
    );
    let rows = code["lines"].as_array().unwrap();
    assert!(rows.len() <= 41, "{}", rows.len());
    assert_eq!(
        rows[0]["text"],
        "// Normalise the customer list and build the mail batch"
    );
    assert!(
        rows.iter().any(|row| row["text"]
            .as_str()
            .is_some_and(|text| text.contains("$('Load Customer')"))),
        "{}",
        dump(code)
    );
    assert_eq!(rows.last().unwrap()["text"], "return rows;");
    assert_eq!(code["truncated"], true);
    let bounds = &context(&mut engine, "Build Batch")["bounds"];
    assert_eq!(bounds["reasons"], json!(["fragment"]), "{}", dump(bounds));
    let short = fragment(&mut engine, "Last Node");
    assert_eq!(short["code"]["truncated"], false);
    assert_eq!(short["code"]["lines"][0]["text"], "return $input.all();");
}

#[test]
fn a_minified_export_gives_the_node_not_the_file() {
    let (_fixture, mut engine) = engine_with(MINIFIED);
    for label in NODES {
        let shown = fragment(&mut engine, label);
        assert_only_own_node(&shown, label);
        let rows = shown["lines"].as_array().unwrap();
        assert_eq!(rows.len(), 1, "{label}: {}", dump(&shown));
        let line = rows[0]["text"].as_str().unwrap();
        assert!(line.starts_with("{\"parameters\":"), "{label}: {line}");
        assert!(line.ends_with('}'), "{label}: {line}");
        assert!(line.len() < 1000, "{label}: {} bytes", line.len());
        assert_eq!(shown["start_line"], 1);
        assert_eq!(shown["end_line"], 1);
        let column = MINIFIED.find(&format!("\"name\":\"{label}\"")).unwrap();
        assert!(shown["start_column"].as_u64().unwrap() < column as u64 + 1);
    }
    let build = fragment(&mut engine, "Build Batch");
    assert_eq!(build["code"]["total_lines"], 73);
    assert_eq!(
        build["code"]["lines"][0]["text"],
        "// Normalise the customer list and build the mail batch"
    );
    assert_eq!(
        build["code"]["lines"].as_array().unwrap().last().unwrap()["text"],
        "return rows;"
    );
}

#[test]
fn crlf_line_ends_give_the_same_span_and_no_carriage_returns() {
    let crlf = PRETTY.replace('\n', "\r\n");
    let (_fixture, mut engine) = engine_with(&crlf);
    let (_other, mut lf_engine) = engine_with(PRETTY);
    for label in NODES {
        let shown = fragment(&mut engine, label);
        let plain = fragment(&mut lf_engine, label);
        let (first, last) = object_lines(PRETTY, label);
        assert_eq!(shown["start_line"], first, "{label}");
        assert_eq!(shown["end_line"], last, "{label}");
        assert_eq!(shown["start_line"], plain["start_line"], "{label}");
        assert_eq!(shown["end_line"], plain["end_line"], "{label}");
        assert_eq!(text(&shown), text(&plain), "{label}");
        assert!(!dump(&shown).contains("\\r"), "{label}: {}", dump(&shown));
    }
}

#[test]
fn secret_values_stay_out_in_both_layouts_and_a_token_name_stays_in() {
    for source in [PRETTY, MINIFIED] {
        let (_fixture, mut engine) = engine_with(source);
        let shown = fragment(&mut engine, "Get Token");
        let all = dump(&shown);
        assert!(!all.contains("leaked-token-123"), "{all}");
        assert!(all.contains("[redacted]"), "{all}");
        assert_only_own_node(&shown, "Get Token");
        let load = dump(&fragment(&mut engine, "Load Customer"));
        assert!(load.contains("crm.example.com/api/customers"), "{load}");
    }
}

#[test]
fn a_workflow_fragment_is_its_header_without_the_nodes() {
    for source in [PRETTY, MINIFIED] {
        let (_fixture, mut engine) = engine_with(source);
        let shown = fragment(&mut engine, "Invoice Mailer");
        let all = text(&shown);
        assert!(all.contains("Invoice Mailer"), "{all}");
        assert!(all.contains("wfInvoiceMail1"), "{all}");
        assert!(!all.contains("jsCode"), "{all}");
        assert!(all.len() < 1000, "{all}");
    }
}
