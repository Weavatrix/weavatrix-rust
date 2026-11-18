use super::{Cue, Shape, patterns};

patterns!(
    "enterprise",
    (
        "repository",
        [
            Cue::All(&[
                Cue::Shape(Shape::PortAdapter),
                Cue::Verb {
                    minimum: 2,
                    words: super::REPOSITORY_VERBS,
                },
            ]),
            Cue::Suffix(&["Repository"]),
            Cue::Segment(&["repository", "repositories"]),
            Cue::Verb {
                minimum: 2,
                words: super::REPOSITORY_VERBS,
            },
        ]
    ),
    (
        "unit_of_work",
        [
            Cue::Suffix(&["UnitOfWork"]),
            Cue::Verb {
                minimum: 2,
                words: &["commit", "rollback"],
            },
        ]
    ),
    (
        "specification",
        [
            Cue::Suffix(&["Specification"]),
            Cue::Verb {
                minimum: 1,
                words: &["is_satisfied", "is_satisfied_by"],
            },
        ]
    ),
    (
        "data_mapper",
        [
            Cue::Suffix(&["Mapper"]),
            Cue::Verb {
                minimum: 1,
                words: &["to_domain", "to_row", "to_record"],
            },
        ]
    ),
    (
        "active_record",
        [
            Cue::All(&[
                Cue::Suffix(&["Record"]),
                Cue::Verb {
                    minimum: 2,
                    words: &["save", "destroy", "reload"],
                },
            ]),
            Cue::Verb {
                minimum: 2,
                words: &["save", "destroy", "reload"],
            },
        ]
    ),
    (
        "dao",
        [
            Cue::Suffix(&["Dao"]),
            Cue::Segment(&["dao"]),
            Cue::Verb {
                minimum: 2,
                words: &["find", "insert", "update", "delete"],
            },
        ]
    ),
    (
        "dto",
        [Cue::Suffix(&["Dto"]), Cue::Segment(&["dto", "dtos"])]
    ),
    (
        "service_layer",
        [Cue::Segment(&[
            "services", "service", "usecase", "usecases"
        ])]
    ),
    ("identity_map", [Cue::Suffix(&["IdentityMap"])]),
    (
        "lazy_load",
        [
            Cue::Suffix(&["Lazy"]),
            Cue::All(&[Cue::Shape(Shape::ProxyWrap), Cue::Prefix(&["Lazy"])]),
        ]
    ),
    ("registry", [Cue::Suffix(&["Registry"])]),
    ("object_pool", [Cue::Suffix(&["Pool"])]),
);
