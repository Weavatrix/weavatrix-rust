use crate::tool_fixture::Fixture;
use blazingly_json::{Value, json};
use weavatrix_rust::{Weavatrix, tools};

fn events(backend: &Fixture, client: &Fixture, extra: &Value) -> Value {
    let mut args = json!({
        "backend": backend.root,
        "clients": [client.root],
        "transport": "event"
    });
    if let (Some(target), Some(source)) = (args.as_object_mut(), extra.as_object()) {
        for (key, value) in source {
            target.insert(key.clone(), value.clone());
        }
    }
    let mut engine = Weavatrix::open(&backend.root).unwrap();
    tools::call(&mut engine, "trace_api_contract", args).unwrap()
}

fn client() -> Fixture {
    let client = Fixture::new();
    client.write("src/client.js", "export const ping = () => 1;\n");
    client
}

fn evidence_lines(rows: &Value) -> Vec<String> {
    rows.as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| row["evidence"].as_str().map(str::to_owned))
        .collect()
}

/// api-build-ci-11: a local function named `send` is not a Kafka producer,
/// and a receiver the file never binds to a broker client only infers one.
#[test]
fn a_file_level_kafka_import_does_not_prove_a_producer() {
    let backend = Fixture::new();
    backend.write(
        "src/messaging/kafka.js",
        "export const kafkaService = { ready: true };\n",
    );
    backend.write(
        "src/dispatch.js",
        "import kafkaService from './messaging/kafka.js'\n\
         const notify = async (data) => data\n\
         const senders = [{service: 'mail', send: notify}]\n\
         export const dispatch = async (data) => {\n\
             for (const {service, send} of senders) {\n\
                 await send(data)\n\
             }\n\
         }\n\
         const services = {}\n\
         export const load = async () => {\n\
             services.kafka = (await import('./messaging/kafka.js')).default\n\
         }\n\
         export const reply = async (body) => {\n\
             const app = (await import('./app.js')).default\n\
             const req = makeRequest(app)\n\
             req.send(body)\n\
         }\n",
    );
    let client = client();
    let report = events(&backend, &client, &json!({}));
    let contracts = &report["transport_contracts"];
    let ambiguous = evidence_lines(&contracts["ambiguous_evidence"]);
    let inferred = evidence_lines(&contracts["inferred_transport_evidence"]);
    assert!(
        !ambiguous
            .iter()
            .chain(&inferred)
            .any(|line| line.contains("await send(data)")),
        "a bare local send(...) is not a producer: {report}"
    );
    assert!(
        inferred.iter().any(|line| line.contains("req.send(body)")),
        "{report}"
    );
    assert!(ambiguous.is_empty(), "{report}");
    assert_eq!(contracts["release_gate"], "PASS", "{report}");
    let text = contracts["inferred_transport_evidence"][0]["classification"]["ambiguity"]
        .as_str()
        .unwrap_or_default();
    assert!(
        text.contains("inferred only from a file-level import"),
        "{text}"
    );
    assert!(!text.contains("exact transport is proven"), "{text}");
}

/// api-build-ci-8: `max_source_files` that stops the walk is incomplete and
/// never a PASS.
#[test]
fn a_source_file_cap_is_incomplete_and_never_passes() {
    let backend = Fixture::new();
    for name in ["a", "b", "c"] {
        backend.write(
            &format!("src/{name}.js"),
            &format!("export const {name} = () => '{name}';\n"),
        );
    }
    let client = client();
    let complete = events(&backend, &client, &json!({}));
    assert_eq!(complete["transport_contracts"]["release_gate"], "PASS");
    let capped = events(&backend, &client, &json!({"max_source_files": 1}));
    let contracts = &capped["transport_contracts"];
    assert_eq!(contracts["status"], "INCOMPLETE", "{capped}");
    assert_eq!(contracts["completeness"]["coverage"], "INCOMPLETE");
    assert_ne!(contracts["release_gate"], "PASS", "{capped}");
    assert_eq!(contracts["totals"]["files_considered"], 1, "{capped}");
    assert_eq!(capped["status"], "INCOMPLETE", "{capped}");
    assert_eq!(capped["completeness"]["complete"], false, "{capped}");
}
