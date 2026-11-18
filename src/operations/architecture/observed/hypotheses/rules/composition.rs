use super::{Cue, Shape, patterns};

patterns!(
    "composition",
    (
        "dependency_injection",
        [
            Cue::Suffix(&["Injector", "Provider"]),
            Cue::Verb {
                minimum: 1,
                words: &["inject", "provide", "resolve"],
            },
        ]
    ),
    (
        "plugin",
        [
            Cue::Segment(&["plugin", "plugins"]),
            Cue::Suffix(&["Plugin"]),
        ]
    ),
    ("service_locator", [Cue::Suffix(&["Locator"])]),
    (
        "null_object",
        [
            Cue::Shape(Shape::NullObject),
            Cue::Suffix(&["NullObject"]),
            Cue::Prefix(&["Null", "Noop", "Empty"]),
        ]
    ),
    (
        "extension_object",
        [Cue::Suffix(&["Extension"]), Cue::Segment(&["extensions"])]
    ),
    ("ambassador", [Cue::Suffix(&["Ambassador"])]),
    (
        "anti_corruption",
        [Cue::Segment(&["anticorruption", "anti_corruption"])]
    ),
    (
        "gateway",
        [
            Cue::Suffix(&["Gateway"]),
            Cue::Segment(&["gateway", "gateways"])
        ]
    ),
);
