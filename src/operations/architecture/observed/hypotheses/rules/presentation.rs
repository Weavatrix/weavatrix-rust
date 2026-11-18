use super::{Cue, Shape, patterns};

patterns!(
    "presentation",
    (
        "mvc",
        [Cue::Every(&[
            &["model", "models"],
            &["view", "views"],
            &["controller", "controllers"],
        ]),]
    ),
    (
        "mvp",
        [Cue::Every(&[
            &["model", "models"],
            &["view", "views"],
            &["presenter", "presenters"]
        ])]
    ),
    (
        "mvvm",
        [Cue::Every(&[
            &["model", "models"],
            &["view", "views"],
            &["viewmodel", "view_model", "viewmodels"],
        ])]
    ),
    (
        "middleware",
        [
            Cue::Shape(Shape::HttpChain),
            Cue::Segment(&["middleware", "middlewares"]),
            Cue::Suffix(&["Middleware"]),
        ]
    ),
    (
        "front_controller",
        [
            Cue::Shape(Shape::FrontDoor),
            Cue::Suffix(&["FrontController"]),
        ]
    ),
    ("view_model", [Cue::Suffix(&["ViewModel"])]),
);
