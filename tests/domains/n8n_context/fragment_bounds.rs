//! `n8n_context` fragment bounds: a tall object, a wide one-line object, a
//! long string with escapes, several documents in one file, non-ASCII text.

use crate::n8n_support::{Fixture, dump};
use blazingly_json::{Value, json};
use weavatrix_rust::{Weavatrix, tools};

fn answer(document: &str, label: &str) -> Value {
    let fixture = Fixture::empty();
    fixture.write("workflows/export.json", document);
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    tools::call(&mut engine, "n8n_context", json!({"label": label})).unwrap()
}

fn rows(answer: &Value) -> &Vec<Value> {
    answer["fragments"][0]["lines"].as_array().unwrap()
}

fn big_set(assignments: usize) -> String {
    let rows = (0..assignments)
        .map(|at| {
            format!(
                "            {{ \"id\": \"a{at}\", \"name\": \"f{at}\", \"value\": \"={{{{ $json.v{at} }}}}\" }}"
            )
        })
        .collect::<Vec<_>>()
        .join(",\n");
    format!(
        "{{\n  \"name\": \"Big\",\n  \"nodes\": [\n    {{\n      \"parameters\": {{\n        \"assignments\": {{\n          \"assignments\": [\n{rows}\n          ]\n        }}\n      }},\n      \"id\": \"n1\",\n      \"name\": \"Big Set\",\n      \"type\": \"n8n-nodes-base.set\",\n      \"typeVersion\": 3.4,\n      \"position\": [0, 0]\n    }}\n  ],\n  \"connections\": {{}},\n  \"id\": \"wf-big\"\n}}\n"
    )
}

#[test]
fn a_tall_node_keeps_its_head_and_the_keys_n8n_writes_last() {
    let reply = answer(&big_set(120), "Big Set");
    let fragment = &reply["fragments"][0];
    assert_eq!(fragment["start_line"], 4, "{}", dump(fragment));
    assert_eq!(fragment["end_line"], 4 + 133 - 1, "{}", dump(fragment));
    let shown = rows(&reply);
    assert_eq!(shown.len(), 41, "{}", dump(fragment));
    assert_eq!(shown[30]["omitted"], 93, "{}", dump(&shown[30]));
    let tail = shown[31..]
        .iter()
        .map(|row| row["text"].as_str().unwrap().trim().to_owned())
        .collect::<Vec<_>>();
    assert!(
        tail.contains(&"\"name\": \"Big Set\",".to_owned()),
        "{tail:?}"
    );
    assert!(
        tail.contains(&"\"type\": \"n8n-nodes-base.set\",".to_owned()),
        "{tail:?}"
    );
    assert_eq!(fragment["truncated"], true);
    let reasons = reply["bounds"]["reasons"].as_array().unwrap();
    assert!(
        reasons.contains(&json!("fragment")),
        "{}",
        dump(&reply["bounds"])
    );
    assert_eq!(reply["bounds"]["complete"], false);
    let small = answer(&big_set(8), "Big Set");
    assert_eq!(small["fragments"][0]["truncated"], false);
    let reasons = small["bounds"]["reasons"].as_array().unwrap();
    assert!(
        !reasons.contains(&json!("fragment")),
        "{}",
        dump(&small["bounds"])
    );
}
#[test]
fn a_wide_one_line_node_is_cut_after_a_whole_value_and_keeps_its_identity() {
    let values = (0..900)
        .map(|at| at.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let document = format!(
        "{{\"name\":\"W\",\"nodes\":[{{\"parameters\":{{\"values\":[{values}]}},\"id\":\"w1\",\"name\":\"Wide\",\"type\":\"n8n-nodes-base.set\",\"typeVersion\":3,\"position\":[0,0]}}],\"connections\":{{}},\"id\":\"wf-w\"}}"
    );
    let reply = answer(&document, "Wide");
    let fragment = &reply["fragments"][0];
    let shown = rows(&reply);
    assert_eq!(shown.len(), 1, "{}", dump(fragment));
    let line = shown[0]["text"].as_str().unwrap();
    assert!(line.len() <= 800, "{} bytes", line.len());
    assert_eq!(shown[0]["text_truncated"], true);
    let last = line.chars().last().unwrap();
    assert!(last == ',' || last.is_ascii_digit(), "{line}");
    assert_eq!(fragment["truncated"], true);
    assert_eq!(fragment["node"]["name"], "Wide");
    assert_eq!(fragment["node"]["type"], "n8n-nodes-base.set");
}

#[test]
fn a_long_string_is_cut_between_escapes_and_the_cut_is_marked() {
    let note = "a\\\"".repeat(200);
    let document = format!(
        "{{\n  \"name\": \"E\",\n  \"nodes\": [\n    {{\n      \"parameters\": {{ \"note\": \"{note}\" }},\n      \"id\": \"e1\",\n      \"name\": \"Escapes\",\n      \"type\": \"n8n-nodes-base.set\",\n      \"typeVersion\": 3,\n      \"position\": [0, 0]\n    }}\n  ],\n  \"connections\": {{}},\n  \"id\": \"wf-e\"\n}}\n"
    );
    let reply = answer(&document, "Escapes");
    let shown = rows(&reply);
    let line = shown[1]["text"].as_str().unwrap();
    let head = line.split("...[+").next().unwrap();
    assert!(head.ends_with("a\\\""), "{line}");
    assert!(line.contains("chars]\""), "{line}");
    assert!(line.len() < 260, "{line}");
    assert_eq!(reply["fragments"][0]["shortened"][0]["key"], "note");
    assert_eq!(reply["fragments"][0]["truncated"], true);
    assert_eq!(shown.last().unwrap()["text"], "    }");
}

#[test]
fn each_document_of_an_array_export_gives_its_own_node() {
    let one = |name: &str, node: &str| {
        format!(
            "  {{\n    \"name\": \"{name}\",\n    \"nodes\": [\n      {{\n        \"parameters\": {{ \"path\": \"{node}\" }},\n        \"id\": \"{node}\",\n        \"name\": \"{node}\",\n        \"type\": \"n8n-nodes-base.webhook\",\n        \"typeVersion\": 2,\n        \"position\": [0, 0]\n      }}\n    ],\n    \"connections\": {{}},\n    \"id\": \"wf-{node}\"\n  }}"
        )
    };
    let document = format!(
        "[\n{},\n{}\n]\n",
        one("First", "Alpha"),
        one("Second", "Beta")
    );
    for (label, start) in [("Alpha", 5), ("Beta", 20)] {
        let reply = answer(&document, label);
        let fragment = &reply["fragments"][0];
        assert_eq!(fragment["start_line"], start, "{label}: {}", dump(fragment));
        assert_eq!(
            fragment["end_line"],
            start + 7,
            "{label}: {}",
            dump(fragment)
        );
        assert_eq!(fragment["node"]["name"], label);
        let all = dump(&fragment["lines"]);
        assert!(
            all.contains(&format!("\\\"path\\\": \\\"{label}\\\"")),
            "{all}"
        );
        assert!(!(all.contains("Alpha") && all.contains("Beta")), "{all}");
    }
}

#[test]
fn non_ascii_text_before_the_name_does_not_move_the_fragment() {
    let document = "{\"name\":\"U\",\"nodes\":[{\"parameters\":{\"note\":\"Привіт, кава \\u2615 \u{2615} naïve\"},\"id\":\"u1\",\"name\":\"Кава ☕\",\"type\":\"n8n-nodes-base.set\",\"typeVersion\":3,\"position\":[0,0]},{\"parameters\":{},\"id\":\"u2\",\"name\":\"Next\",\"type\":\"n8n-nodes-base.set\",\"typeVersion\":3,\"position\":[1,0]}],\"connections\":{},\"id\":\"wf-u\"}";
    let reply = answer(document, "Кава ☕");
    let fragment = &reply["fragments"][0];
    assert_eq!(fragment["node"]["name"], "Кава ☕", "{}", dump(fragment));
    let line = rows(&reply)[0]["text"].as_str().unwrap();
    assert!(
        line.starts_with("{\"parameters\":{\"note\":\"Привіт"),
        "{line}"
    );
    assert!(line.ends_with("\"position\":[0,0]}"), "{line}");
    assert!(!line.contains("Next"), "{line}");
}
