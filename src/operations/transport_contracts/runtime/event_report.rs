//! The event-contract answer: unresolved rows, the bounds that cut the scan,
//! and the release gate they decide.

use super::{
    Certainty, Evaluation, INFERRED_TRANSPORT, Observation, RUNTIME_SCHEMA, RuntimeAggregate,
    ScanSummary, Value, json,
};

/// Unresolved event rows. Ambiguous rows block the release gate; rows whose
/// transport is only inferred from a file import are listed but do not.
pub(super) struct Unresolved {
    ambiguous_total: usize,
    inferred_total: usize,
    ambiguous: Vec<Value>,
    inferred: Vec<Value>,
}

/// Rows whose destination is computed or whose transport is ambiguous, minus
/// the locations runtime evidence resolved.
pub(super) fn unresolved(
    observations: &[Observation],
    runtime: &RuntimeAggregate,
    limit: usize,
) -> Unresolved {
    let (inferred, ambiguous): (Vec<&Observation>, Vec<&Observation>) = observations
        .iter()
        .filter(|observation| {
            (observation.resource.is_none() || observation.certainty == Certainty::Ambiguous)
                && !runtime.resolved_locations.contains(&(
                    observation.repository.clone(),
                    observation.path.clone(),
                    observation.line,
                ))
        })
        .partition(|observation| {
            observation
                .uncertainty
                .as_deref()
                .is_some_and(|text| text.starts_with(INFERRED_TRANSPORT))
        });
    Unresolved {
        ambiguous_total: ambiguous.len(),
        inferred_total: inferred.len(),
        ambiguous: rows(&ambiguous, limit),
        inferred: rows(&inferred, limit),
    }
}

/// Every bound that stopped the analysis before it saw everything.
pub(super) fn incompleteness(
    summary: &ScanSummary,
    max_files: usize,
    evaluated: &Evaluation,
    max_contracts: usize,
) -> Vec<String> {
    let mut reasons = Vec::new();
    if summary.file_limit_hit {
        reasons.push(format!(
            "max_source_files {max_files} read {} of {} visible source files; raise max_source_files",
            summary.files_considered, summary.files_total
        ));
    }
    if evaluated.contracts_total > max_contracts {
        reasons.push(format!(
            "max_endpoints {max_contracts} kept {max_contracts} of {} event contracts; raise max_endpoints",
            evaluated.contracts_total
        ));
    }
    reasons
}

fn rows(observations: &[&Observation], limit: usize) -> Vec<Value> {
    observations
        .iter()
        .take(limit)
        .map(|observation| observation.to_json())
        .collect()
}

fn release_gate(unresolved: &Unresolved, reasons: &[String]) -> &'static str {
    if !reasons.is_empty() {
        "BLOCKED_INCOMPLETE_TRANSPORT_EVIDENCE"
    } else if unresolved.ambiguous_total > 0 {
        "BLOCKED_AMBIGUOUS_TRANSPORT_EVIDENCE"
    } else {
        "PASS"
    }
}

pub(super) fn event_contract_response(
    evaluated: &Evaluation,
    observation_count: usize,
    unresolved: &Unresolved,
    summary: &ScanSummary,
    runtime: &RuntimeAggregate,
    reasons: &[String],
) -> Value {
    let complete = reasons.is_empty();
    json!({
        "status": if complete { "COMPLETE" } else { "INCOMPLETE" },
        "release_gate": release_gate(unresolved, reasons),
        "transport": "event",
        "transportContractsV": 3,
        "model_version": 2,
        "totals": {
            "contracts": evaluated.contracts.len(),
            "contracts_total": evaluated.contracts_total,
            "observations": observation_count,
            "matches": evaluated.matches.len(),
            "mismatches": evaluated.mismatches.len(),
            "ambiguities": evaluated.ambiguities.len() + unresolved.ambiguous_total,
            "inferred_transport_rows": unresolved.inferred_total,
            "files_total": summary.files_total,
            "files_considered": summary.files_considered,
            "files_scanned": summary.files_scanned,
            "files_without_transport_markers": summary.files_without_transport_markers,
            "files_without_transport_extractor": summary.files_without_transport_extractor,
            "files_unreadable": summary.files_unreadable,
            "files_skipped_oversize": summary.files_skipped_oversize
            ,"runtime_observations": runtime.observation_count
            ,"runtime_resolved": runtime.resolved_locations.len()
        },
        "contracts": evaluated.contracts,
        "matches": evaluated.matches,
        "mismatches": evaluated.mismatches,
        "ambiguities": evaluated.ambiguities,
        "ambiguous_evidence": unresolved.ambiguous,
        "inferred_transport_evidence": unresolved.inferred,
        "runtimeEvidence": {
            "status": runtime.status(),
            "present": runtime.present,
            "schema": RUNTIME_SCHEMA,
            "reports": runtime.reports,
            "resolvedDynamicLocations": runtime.resolved_locations.len(),
            "reasons": runtime.reasons,
            "absenceReasons": runtime.absence_reasons
        },
        "completeness": {
            "complete": complete,
            "coverage": if complete { "COMPLETE" } else { "INCOMPLETE" },
            "reasons": reasons
        },
        "precision": "tokenized call-shape evidence plus graph-domain fallback",
        "semantics": {
            "kafka": "topic and producer/consumer role; consumer group is delivery metadata",
            "amqp": "direct queue matching plus exchange/binding/routing-key compatibility",
            "rabbitmq": "classified independently from generic AMQP while sharing AMQP routing compatibility",
            "jms": "topic/queue destination and producer/consumer role",
            "nats": "subject and publisher/subscriber role",
            "aws": "SQS queue and SNS topic are distinct; cross-service delivery requires explicit subscription evidence"
        },
        "production_first": true,
        "network": "NONE",
        "process": "NONE",
        "source_mutation": "NONE"
    })
}
