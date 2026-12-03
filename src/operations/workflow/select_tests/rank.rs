//! Ranking: code evidence first, then parent-module mentions, each ordered by
//! the distance of that evidence, the strongest reason, the number of
//! reasons, and path. Suites reached only through a dispatch hub without
//! naming a reaching key form a separate weak tail.

use blazingly_json::{Value, json};
use std::cmp::Reverse;
use std::collections::BTreeMap;

/// Most reasons one listed suite carries; the rest are counted.
const REASONS_LISTED: usize = 3;

#[derive(Default)]
pub(super) struct Selected {
    reasons: BTreeMap<String, Vec<(Value, u64)>>,
    strong_reasons: usize,
}

pub(super) struct Ranked {
    pub tests: Vec<Value>,
    pub selected_total: usize,
    pub weak_tests: Vec<String>,
    pub weak_total: usize,
}

/// One suite's rank: its tier, the distance of the evidence in that tier, its
/// strongest reason, and how many reasons it has.
#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct Rank {
    tier: Reverse<u8>,
    distance: u64,
    strength: Reverse<u8>,
    reasons: Reverse<usize>,
}

impl Selected {
    pub(super) fn strong_reasons(&self) -> usize {
        self.strong_reasons
    }

    pub(super) fn has_strong_reason(&self, path: &str, file: &str) -> bool {
        self.reasons.get(path).is_some_and(|reasons| {
            reasons.iter().any(|(reason, _)| {
                tier(strength(reason)) == 2
                    && reason
                        .get("changed")
                        .or_else(|| reason.get("via"))
                        .and_then(Value::as_str)
                        == Some(file)
            })
        })
    }

    pub(super) fn record(&mut self, path: &str, reason: Value, distance: u64) {
        let reasons = self.reasons.entry(path.to_owned()).or_default();
        if !reasons.iter().any(|(known, _)| *known == reason) {
            self.strong_reasons += usize::from(tier(strength(&reason)) == 2);
            reasons.push((reason, distance));
        }
    }

    /// Ranks every selected suite and lists at most `max_tests` of them: the
    /// ranked suites first, then the weak tail by distance and path.
    pub(super) fn rank(self, max_tests: usize) -> Ranked {
        let mut ranked = self
            .reasons
            .into_iter()
            .map(|(path, mut reasons)| {
                reasons.sort_by_key(|(reason, distance)| (Reverse(strength(reason)), *distance));
                (rank_of(&reasons), path, reasons)
            })
            .collect::<Vec<_>>();
        ranked.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
        let (weak, tests): (Vec<_>, Vec<_>) = ranked
            .into_iter()
            .partition(|(rank, _, _)| rank.tier.0 == 0);
        let selected_total = tests.len();
        let weak_total = weak.len();
        let tests = tests
            .into_iter()
            .take(max_tests)
            .map(|(rank, path, reasons)| listed(&path, rank.distance, reasons))
            .collect::<Vec<_>>();
        let weak_tests = weak
            .into_iter()
            .take(max_tests.saturating_sub(tests.len()))
            .map(|(_, path, _)| path)
            .collect();
        Ranked {
            tests,
            selected_total,
            weak_tests,
            weak_total,
        }
    }
}

fn rank_of(reasons: &[(Value, u64)]) -> Rank {
    let strongest = reasons
        .iter()
        .map(|(reason, _)| strength(reason))
        .max()
        .unwrap_or(0);
    let ranked_tier = tier(strongest);
    let distance = reasons
        .iter()
        .filter(|(reason, _)| tier(strength(reason)) == ranked_tier)
        .map(|(_, distance)| *distance)
        .min()
        .unwrap_or(u64::MAX);
    Rank {
        tier: Reverse(ranked_tier),
        distance,
        strength: Reverse(strongest),
        reasons: Reverse(reasons.len()),
    }
}

/// `distance` is that of the evidence the suite is ranked by.
fn listed(path: &str, distance: u64, reasons: Vec<(Value, u64)>) -> Value {
    let total = reasons.len();
    let mut entry = json!({
        "path": path,
        "distance": distance,
        "reasons": reasons
            .into_iter()
            .take(REASONS_LISTED)
            .map(|(reason, _)| reason)
            .collect::<Vec<_>>()
    });
    if total > REASONS_LISTED
        && let Some(object) = entry.as_object_mut()
    {
        object.insert("reasons_total".to_owned(), json!(total));
    }
    entry
}

/// How directly one reason ties a suite to the change.
fn strength(reason: &Value) -> u8 {
    match reason["kind"].as_str() {
        Some("changed_test") => 6,
        Some("in_file_tests") => 5,
        Some("name_convention") => 4,
        Some("dispatch_key" | "dependent") => 3,
        Some("module_mention") => 1,
        _ => 0,
    }
}

/// 2: code evidence (a changed suite, in-file tests, a runner name, a direct
/// dependency, a dispatch key); 1: only a parent-module mention in the text;
/// 0: only a dependency through a dispatch hub, the weak tail.
fn tier(strength: u8) -> u8 {
    match strength {
        0 => 0,
        1 | 2 => 1,
        _ => 2,
    }
}
