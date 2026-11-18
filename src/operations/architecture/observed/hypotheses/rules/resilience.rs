use super::{Cue, patterns};

patterns!(
    "resilience",
    (
        "circuit_breaker",
        [
            Cue::Suffix(&["CircuitBreaker"]),
            Cue::Verb {
                minimum: 2,
                words: &["allow", "record_success", "record_failure", "trip"],
            },
        ]
    ),
    (
        "retry",
        [
            Cue::Suffix(&["Retry"]),
            Cue::Verb {
                minimum: 1,
                words: &["retry", "attempt"],
            },
        ]
    ),
    ("bulkhead", [Cue::Suffix(&["Bulkhead"])]),
    ("timeout", [Cue::Segment(&["timeout", "timeouts"])]),
    (
        "rate_limit",
        [
            Cue::Suffix(&["RateLimiter", "Limiter"]),
            Cue::Verb {
                minimum: 1,
                words: &["acquire", "throttle"],
            },
        ]
    ),
    ("backoff", [Cue::Suffix(&["Backoff"])]),
);
