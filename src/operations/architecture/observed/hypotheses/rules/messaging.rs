use super::{Cue, patterns};

patterns!(
    "messaging",
    (
        "event_bus",
        [
            Cue::Suffix(&["EventBus", "EventHandler"]),
            Cue::All(&[
                Cue::Segment(&["events"]),
                Cue::Verb {
                    minimum: 1,
                    words: &["publish", "dispatch", "emit"],
                },
            ]),
        ]
    ),
    (
        "pub_sub",
        [
            Cue::Verb {
                minimum: 2,
                words: &["publish", "subscribe"],
            },
            Cue::Suffix(&["Publisher", "Subscriber"]),
        ]
    ),
    (
        "cqrs",
        [Cue::Every(&[
            &["command", "commands"],
            &["query", "queries"]
        ])]
    ),
    (
        "event_sourcing",
        [
            Cue::Suffix(&["EventStore"]),
            Cue::Verb {
                minimum: 2,
                words: &["append", "replay"],
            },
        ]
    ),
    (
        "saga",
        [
            Cue::Suffix(&["Saga"]),
            Cue::Verb {
                minimum: 1,
                words: &["compensate"],
            },
        ]
    ),
    (
        "outbox",
        [Cue::Suffix(&["Outbox"]), Cue::Segment(&["outbox"])]
    ),
    ("inbox", [Cue::Suffix(&["Inbox"]), Cue::Segment(&["inbox"])]),
    (
        "message_queue",
        [
            Cue::Segment(&["queue", "queues", "worker", "workers", "jobs", "job"]),
            Cue::Suffix(&["Consumer", "Producer"]),
        ]
    ),
);
