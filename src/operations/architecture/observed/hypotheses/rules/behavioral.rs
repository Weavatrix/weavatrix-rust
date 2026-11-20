use super::{Cue, Shape, patterns};

patterns!(
    "gof-behavioral",
    (
        "chain_of_responsibility",
        [
            Cue::Shape(Shape::WrapChain),
            Cue::Segment(&["handlers", "pipelines", "pipeline"]),
        ]
    ),
    (
        "command",
        [
            Cue::All(&[
                Cue::Suffix(&["Command"]),
                Cue::Verb {
                    minimum: 1,
                    words: &["execute", "undo"],
                },
            ]),
            Cue::Verb {
                minimum: 1,
                words: &["execute", "undo"],
            },
        ]
    ),
    (
        "interpreter",
        [
            Cue::Suffix(&["Interpreter"]),
            Cue::Verb {
                minimum: 1,
                words: &["interpret", "evaluate"],
            },
        ]
    ),
    (
        "iterator",
        [
            Cue::Suffix(&["Iterator"]),
            Cue::Verb {
                minimum: 1,
                words: &["next", "has_next"],
            },
        ]
    ),
    (
        "mediator",
        [Cue::Shape(Shape::Hub), Cue::Suffix(&["Mediator"])]
    ),
    (
        "memento",
        [
            Cue::Suffix(&["Memento"]),
            Cue::Verb {
                minimum: 2,
                words: &["snapshot", "restore", "memento"],
            },
        ]
    ),
    (
        "observer",
        [
            Cue::Shape(Shape::Fanout),
            Cue::Suffix(&["Observer", "Subscriber"]),
            Cue::Verb {
                minimum: 1,
                words: &["subscribe", "unsubscribe", "notify", "emit", "listen"],
            },
        ]
    ),
    ("state", [Cue::Shape(Shape::StateLink)]),
    (
        "strategy",
        [Cue::Shape(Shape::Polymorphic), Cue::Suffix(&["Strategy"])]
    ),
    (
        "template_method",
        [
            Cue::Suffix(&["Template"]),
            Cue::Verb {
                minimum: 1,
                words: &["template", "hook"],
            },
        ]
    ),
    (
        "visitor",
        [
            Cue::Shape(Shape::Mutual),
            Cue::Suffix(&["Visitor"]),
            Cue::Verb {
                minimum: 1,
                words: &["accept", "visit"],
            },
        ]
    ),
);
