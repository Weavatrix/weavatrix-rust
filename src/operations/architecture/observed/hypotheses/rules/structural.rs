use super::{Cue, Shape, patterns};

patterns!(
    "gof-structural",
    (
        "adapter",
        [Cue::Shape(Shape::ForeignAdapt), Cue::Suffix(&["Adapter"])]
    ),
    ("bridge", [Cue::Suffix(&["Bridge"])]),
    (
        "composite",
        [Cue::Shape(Shape::Composite), Cue::Suffix(&["Composite"])]
    ),
    (
        "decorator",
        [Cue::Shape(Shape::Wraps), Cue::Suffix(&["Decorator"])]
    ),
    (
        "facade",
        [Cue::Shape(Shape::Facade), Cue::Suffix(&["Facade"])]
    ),
    (
        "flyweight",
        [
            Cue::Shape(Shape::Flyweight),
            Cue::Suffix(&["Flyweight"]),
            Cue::Verb {
                minimum: 2,
                words: &["acquire", "intern", "pool"],
            },
        ]
    ),
    (
        "proxy",
        [Cue::Shape(Shape::ProxyWrap), Cue::Suffix(&["Proxy"])]
    ),
);
