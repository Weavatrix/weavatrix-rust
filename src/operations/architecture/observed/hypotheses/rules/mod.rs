//! Detection policy, split the way the Gang of Four is split, plus the
//! families after it. Lift this directory out and replace a table to change
//! what counts. `detect` does not invent names.

mod behavioral;
mod composition;
mod creational;
mod enterprise;
pub(super) mod languages;
mod messaging;
mod presentation;
mod resilience;
mod structural;

pub(super) const TABLE: &str = "weavatrix.architecture-rules.v1";
pub(super) const VERSION: &str = "1";
pub(super) const EVIDENCE_CAP: usize = 4;
pub(super) const STYLE_RANK: &[&str] = &["ports_and_adapters", "onion", "layered"];
pub(super) const ORGANIZATION: &str = "modular_source";
pub(super) const STATUS_RANK: &[Tier] = &[
    Tier {
        status: "SUPPORTED",
        basis: "highest ranked supported style",
    },
    Tier {
        status: "CANDIDATE",
        basis: "highest ranked candidate; no supported style",
    },
    Tier {
        status: "CONTRADICTED",
        basis: "highest ranked contradicted style; no supported or candidate style",
    },
];
pub(super) const UNMATCHED_STATUS: &str = "INSUFFICIENT_EVIDENCE";
pub(super) const UNMATCHED_BASIS: &str = "no ranked style cleared its evidence rule";
pub(super) const PATTERN_SUPPORTED: &str = "SUPPORTED";
pub(super) const PATTERN_CANDIDATE: &str = "CANDIDATE";
pub(super) const PATTERN_PROVED: &str =
    "structure matched on a complete capture, or the named type is implemented";
pub(super) const PATTERN_PARTIAL: &str = "structure matched, and the capture is incomplete";
pub(super) const PATTERN_NAMED: &str = "a cue matched; a title or a verb is not proof by itself";
pub(super) const SYMBOL_KINDS: &[&str] = &[
    "trait",
    "struct",
    "enum",
    "function",
    "method",
    "type_alias",
];
pub(super) const IMPLEMENTS: &str = "implements";
pub(super) const REPOSITORY_VERBS: &[&str] = &[
    "load", "save", "find", "persist", "fetch", "store", "delete", "insert",
];
pub(super) const NOTE: &str = "Replace a rules file to change one family. A shape can name a pattern when the title is different. gaps name an unfinished shape or a better substitute. closure is shape, hint, or title. A cross-directory port or an inward directory chain can name a style when the folder title is wrong. detection.health summarizes the style, proved patterns, named patterns, and open gaps. Uncontrolled code is counted there and does not by itself raise health. Style smells stay on health.smells. architecture.idiom names a language layout when that language and its folders are present, and it names the style only after ranked styles miss. repositories, one to eight, adds detection.services with nodes, package links, a topology, gaps, and weak spots. Hypothesis rows stay. Deployment stays a hypothesis because packages do not prove it.";

pub(super) struct Tier {
    pub status: &'static str,
    pub basis: &'static str,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Shape {
    PortAdapter,
    Polymorphic,
    Constructs,
    AbstractFamily,
    Wraps,
    WrapChain,
    ForeignAdapt,
    ProxyWrap,
    Composite,
    ManyMethods,
    SingleInstance,
    Facade,
    Hub,
    Mutual,
    Fanout,
    StateLink,
    ThreeRoles,
    HttpChain,
    FrontDoor,
    NullObject,
    Flyweight,
}

pub(super) enum Cue {
    Segment(&'static [&'static str]),
    Suffix(&'static [&'static str]),
    Prefix(&'static [&'static str]),
    Every(&'static [&'static [&'static str]]),
    Verb {
        minimum: u8,
        words: &'static [&'static str],
    },
    Shape(Shape),
    All(&'static [Cue]),
}

pub(super) struct Pattern {
    pub name: &'static str,
    pub group: &'static str,
    pub cues: &'static [Cue],
}

macro_rules! patterns {
    ($group:literal, $(($name:literal, [$($cue:expr),* $(,)?])),* $(,)?) => {
        pub(super) const PATTERNS: &[crate::operations::architecture::observed::hypotheses::rules::Pattern] = &[
            $(crate::operations::architecture::observed::hypotheses::rules::Pattern {
                name: $name,
                group: $group,
                cues: &[$($cue),*],
            }),*
        ];
    };
}

pub(super) use patterns;

pub(super) fn groups() -> [&'static [Pattern]; 8] {
    [
        creational::PATTERNS,
        structural::PATTERNS,
        behavioral::PATTERNS,
        enterprise::PATTERNS,
        presentation::PATTERNS,
        messaging::PATTERNS,
        resilience::PATTERNS,
        composition::PATTERNS,
    ]
}

pub(super) fn shape_name(shape: Shape) -> &'static str {
    match shape {
        Shape::PortAdapter => "port_adapter",
        Shape::Polymorphic => "polymorphic",
        Shape::Constructs => "constructs",
        Shape::AbstractFamily => "abstract_family",
        Shape::Wraps => "wraps",
        Shape::WrapChain => "wrap_chain",
        Shape::ForeignAdapt => "foreign_adapt",
        Shape::ProxyWrap => "proxy_wrap",
        Shape::Composite => "composite",
        Shape::ManyMethods => "many_methods",
        Shape::SingleInstance => "single_instance",
        Shape::Facade => "facade",
        Shape::Hub => "hub",
        Shape::Mutual => "mutual",
        Shape::Fanout => "fanout",
        Shape::StateLink => "state_link",
        Shape::ThreeRoles => "three_roles",
        Shape::HttpChain => "http_chain",
        Shape::FrontDoor => "front_door",
        Shape::NullObject => "null_object",
        Shape::Flyweight => "flyweight",
    }
}

pub(super) fn proof(cues: &[Cue]) -> &'static str {
    let mut hint = false;
    for cue in cues {
        match cue_proof(cue) {
            "shape" => return "shape",
            "hint" => hint = true,
            _ => {}
        }
    }
    if hint { "hint" } else { "title" }
}

fn cue_proof(cue: &Cue) -> &'static str {
    match cue {
        Cue::Shape(shape) if strong(*shape) => "shape",
        Cue::Shape(_) => "hint",
        Cue::All(inner) => proof(inner),
        Cue::Segment(_) | Cue::Suffix(_) | Cue::Prefix(_) | Cue::Every(_) | Cue::Verb { .. } => {
            "title"
        }
    }
}

pub(super) fn strong(shape: Shape) -> bool {
    matches!(
        shape,
        Shape::PortAdapter
            | Shape::Polymorphic
            | Shape::Constructs
            | Shape::AbstractFamily
            | Shape::Wraps
            | Shape::WrapChain
            | Shape::ForeignAdapt
            | Shape::ProxyWrap
            | Shape::Composite
            | Shape::StateLink
            | Shape::NullObject
    )
}
