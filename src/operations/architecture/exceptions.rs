//! Accepted exceptions, and the ones a verification must not honour.
//!
//! An exception suppresses one fingerprint until its optional `expires` date
//! (`YYYY-MM-DD`, inclusive, compared with the current UTC date) has passed.
//! `active: false` switches it off. An exception that cannot apply is never
//! dropped silently: it is listed with the reason, and its violation stays
//! where the ratchet puts it.

use blazingly_json::{Value, json};
use std::collections::BTreeSet;
use std::time::{SystemTime, UNIX_EPOCH};

pub(super) struct Review {
    pub accepted: BTreeSet<String>,
    pub ignored: Vec<Value>,
}

pub(super) fn review(contract: &Value) -> Review {
    let today = today();
    let mut accepted = BTreeSet::new();
    let mut ignored = Vec::new();
    let declared = contract["exceptions"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    for (index, exception) in declared.iter().enumerate() {
        let Some(fingerprint) = exception.get("fingerprint").and_then(Value::as_str) else {
            ignored.push(json!({"index": index, "reason": "the exception has no fingerprint"}));
            continue;
        };
        let reason = if exception.get("active") == Some(&Value::Bool(false)) {
            Some("active is false".to_owned())
        } else {
            match exception.get("expires") {
                None | Some(Value::Null) => None,
                Some(expires) => match expires.as_str().and_then(days) {
                    None => Some(format!("expires {expires} is not a YYYY-MM-DD date")),
                    Some(day) if day < today => Some(format!("expired on {expires}")),
                    Some(_) => None,
                },
            }
        };
        match reason {
            Some(reason) => ignored.push(json!({"fingerprint": fingerprint, "reason": reason})),
            None => {
                accepted.insert(fingerprint.to_owned());
            }
        }
    }
    Review { accepted, ignored }
}

/// Exception fingerprints that match no violation of this revision.
pub(super) fn stale(contract: &Value, present: &BTreeSet<String>) -> Vec<String> {
    contract["exceptions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|exception| exception.get("fingerprint")?.as_str())
        .filter(|fingerprint| !present.contains(*fingerprint))
        .map(str::to_owned)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// Whether a `YYYY-MM-DD` date is before the current UTC date.
pub(super) fn has_passed(date: &str) -> Option<bool> {
    days(date).map(|day| day < today())
}

fn today() -> i64 {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    i64::try_from(seconds / 86_400).unwrap_or(i64::MAX)
}

/// Days since 1970-01-01 of a strict `YYYY-MM-DD` date.
pub(super) fn days(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let number = |range: std::ops::Range<usize>| -> Option<i64> {
        let digits = text.get(range)?;
        digits
            .bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| digits.parse().ok())?
    };
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let length = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => return None,
    };
    if !(1..=length).contains(&day) {
        return None;
    }
    let shifted = if month <= 2 { year - 1 } else { year };
    let era = shifted.div_euclid(400);
    let year_of_era = shifted - era * 400;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    Some(era * 146_097 + day_of_era - 719_468)
}

#[cfg(test)]
mod tests {
    use super::days;

    #[test]
    fn dates_are_strict_calendar_days() {
        assert_eq!(days("1970-01-01"), Some(0));
        assert_eq!(days("2000-03-01"), Some(11_017));
        assert_eq!(
            days("2024-02-29").map(|day| day - days("2024-02-28").unwrap()),
            Some(1)
        );
        for wrong in [
            "2023-02-29",
            "2026-13-01",
            "26-01-01",
            "2026-1-01",
            "12345",
            "2026-01-0x",
        ] {
            assert_eq!(days(wrong), None, "{wrong}");
        }
    }
}
