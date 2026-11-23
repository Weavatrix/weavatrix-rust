//! Runtime-correctness review over local repository evidence.

mod rules;
mod source;
#[cfg(test)]
mod tests;

use crate::engine::RepositoryState;
use crate::operations::health::audit::severity_at_least;
use blazingly_json::{Value, json};
use rules::{RULES, finding_id};
use source::{async_context_lines, runtime_code};
use std::collections::BTreeSet;

pub(in crate::operations::health) use source::{product_sources, rust_cfg_test_lines};

/// One reviewable source: repository path, language identifier, and body.
pub(in crate::operations) type Source = (String, String, String);

/// Findings, files scanned, and whether the cap truncated the review.
#[cfg(any(feature = "git", test))]
pub(super) type RuntimeReview = (Vec<Value>, usize, bool);

/// Runs the rule set over arbitrary source text for worktree and Git baselines.
#[cfg(any(feature = "git", test))]
pub(in crate::operations::health) fn runtime_findings(
    sources: impl IntoIterator<Item = Source>,
    max: usize,
) -> RuntimeReview {
    let (mut findings, scanned) = review(sources, 0);
    let truncated = findings.len() > max;
    findings.truncate(max);
    (findings, scanned, truncated)
}

/// Every finding at or above `min_severity`, sorted by id, and the number of
/// files read. The cap is applied by the caller, after counting, so a verdict
/// and a total never depend on how many findings were asked for.
fn review(sources: impl IntoIterator<Item = Source>, min_severity: u8) -> (Vec<Value>, usize) {
    let mut findings = Vec::new();
    let mut scanned = 0_usize;
    for (path, language, text) in sources {
        scanned += 1;
        let ignored_lines = if language == "rust" {
            rust_cfg_test_lines(&text)
        } else {
            BTreeSet::new()
        };
        let code = runtime_code(&path, &text);
        let async_lines = async_context_lines(&path, &language, &code);
        for (offset, (line, code_line)) in text.lines().zip(code.lines()).enumerate() {
            if ignored_lines.contains(&(offset + 1)) || line.len() > 400 {
                continue;
            }
            for rule in RULES {
                if !rule.languages.is_empty() && !rule.languages.contains(&language.as_str()) {
                    continue;
                }
                // The empty-catch severity depends on the matched line, so its
                // minimum-severity gate runs after the match.
                let adjustable = rule.id == "runtime.empty_catch";
                if !adjustable && !severity_at_least(rule.severity, min_severity) {
                    continue;
                }
                if rule.id == "runtime.blocking_call_in_async"
                    && !async_lines.contains(&(offset + 1))
                {
                    continue;
                }
                if (rule.matches)(code_line) {
                    let (severity, message) =
                        if adjustable && rules::handler_is_commented(line, code_line) {
                            (
                                "low",
                                "empty catch/except carries an inline comment; stated \
                                 best-effort or cleanup intent - review, not an error",
                            )
                        } else {
                            (rule.severity, rule.message)
                        };
                    if !severity_at_least(severity, min_severity) {
                        continue;
                    }
                    findings.push(json!({
                        "id": finding_id(rule.id, &path, line),
                        "rule": rule.id,
                        "category": "runtime",
                        "severity": severity,
                        "file": path,
                        "line": offset + 1,
                        "language": language,
                        "message": message,
                        "evidence": line.trim(),
                    }));
                }
            }
        }
    }
    findings.sort_by(|left, right| left["id"].as_str().cmp(&right["id"].as_str()));
    (findings, scanned)
}

/// Bounded runtime-correctness review over production source.
pub(super) fn runtime(
    state: &RepositoryState,
    max: usize,
    enabled: bool,
    min_severity: u8,
) -> Value {
    let threshold = if enabled { min_severity } else { u8::MAX };
    let (mut findings, scanned) = review(product_sources(state), threshold);
    let total = findings.len();
    let truncated = total > max;
    findings.truncate(max);
    json!({
        "status": if total == 0 {"PASS"} else {"REVIEW"},
        "execution": {"status": "COMPLETE"},
        "static_analysis": {
            "present": true,
            "scope": "bounded line-level rules over production source"
        },
        "runtime_evidence": {
            "present": false,
            "reason": "run_audit does not execute the repository or ingest profiler and telemetry data"
        },
        "rules": RULES.iter().map(|rule| rule.id).collect::<Vec<_>>(),
        "files_scanned": scanned,
        "findings_total": total,
        "truncated": truncated,
        "findings": findings,
        "caveat": "bounded syntax-context patterns over production source; no data-flow or execution",
    })
}
