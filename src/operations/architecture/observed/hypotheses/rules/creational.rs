use super::{Cue, Shape, patterns};

patterns!(
    "gof-creational",
    (
        "factory_method",
        [
            Cue::Shape(Shape::Constructs),
            Cue::Suffix(&["Factory"]),
            Cue::Verb {
                minimum: 1,
                words: &["create", "make", "compose"],
            },
        ]
    ),
    (
        "abstract_factory",
        [
            Cue::Shape(Shape::AbstractFamily),
            Cue::Suffix(&["AbstractFactory"]),
        ]
    ),
    (
        "builder",
        [
            Cue::All(&[
                Cue::Shape(Shape::ManyMethods),
                Cue::Verb {
                    minimum: 1,
                    words: &["build", "finish", "assemble"],
                },
            ]),
            Cue::Suffix(&["Builder"]),
        ]
    ),
    (
        "prototype",
        [
            Cue::Suffix(&["Prototype"]),
            Cue::Verb {
                minimum: 1,
                words: &["clone", "duplicate", "copy_from"],
            },
        ]
    ),
    (
        "singleton",
        [
            Cue::Shape(Shape::SingleInstance),
            Cue::Suffix(&["Singleton"]),
        ]
    ),
);
