//! Language layouts. Ranked styles still win the style name.

use std::collections::{BTreeMap, BTreeSet};

struct Idiom {
    name: &'static str,
    languages: &'static [&'static str],
    groups: &'static [&'static [&'static str]],
    /// The first group has to be a directory, not only a file stem.
    anchor: bool,
}

const IDIOMS: &[Idiom] = &[
    Idiom {
        name: "django",
        languages: &["python"],
        groups: &[&["models"], &["views"], &["templates", "urls"]],
        anchor: true,
    },
    Idiom {
        name: "fastapi",
        languages: &["python"],
        groups: &[&["routers", "router"], &["schemas", "endpoints"]],
        anchor: true,
    },
    Idiom {
        name: "flask",
        languages: &["python"],
        groups: &[&["blueprints", "blueprint"]],
        anchor: true,
    },
    Idiom {
        name: "spring",
        languages: &["java", "kotlin"],
        groups: &[
            &["controller", "controllers"],
            &["service", "services"],
            &["repository", "repositories"],
        ],
        anchor: true,
    },
    Idiom {
        name: "three_tier",
        languages: &["csharp"],
        groups: &[
            &["controller", "controllers"],
            &["service", "services"],
            &["repository", "repositories"],
        ],
        anchor: true,
    },
    Idiom {
        name: "nest",
        languages: &["javascript", "typescript"],
        groups: &[
            &["modules", "module"],
            &["controllers", "controller"],
            &["providers", "services", "service"],
        ],
        anchor: true,
    },
    Idiom {
        name: "react",
        languages: &["javascript", "typescript"],
        groups: &[&["components", "component"], &["hooks", "hook"]],
        anchor: true,
    },
    Idiom {
        name: "next",
        languages: &["javascript", "typescript"],
        groups: &[&["app", "pages"], &["layout", "page"]],
        anchor: true,
    },
    Idiom {
        name: "rails",
        languages: &["ruby"],
        groups: &[&["models"], &["controllers"], &["views"]],
        anchor: true,
    },
    Idiom {
        name: "laravel",
        languages: &["php"],
        groups: &[&["controllers", "controller"], &["models", "model"]],
        anchor: true,
    },
    Idiom {
        name: "mvvm",
        languages: &["swift"],
        groups: &[
            &["viewmodels", "view_model", "viewmodel"],
            &["views", "view"],
        ],
        anchor: true,
    },
    Idiom {
        name: "hexagonal",
        languages: &["go"],
        groups: &[
            &["cmd"],
            &["internal"],
            &["ports", "port", "api", "contracts", "contract"],
        ],
        anchor: true,
    },
    Idiom {
        name: "rust_workspace",
        languages: &["rust"],
        groups: &[&["crates"]],
        anchor: true,
    },
];

pub(in crate::operations::architecture::observed::hypotheses) fn matched(
    languages: &BTreeSet<String>,
    segments: &BTreeMap<String, Vec<String>>,
    directories: &BTreeSet<String>,
) -> Option<&'static str> {
    IDIOMS
        .iter()
        .find(|idiom| fits(idiom, languages, segments, directories))
        .map(|idiom| idiom.name)
}

fn fits(
    idiom: &Idiom,
    languages: &BTreeSet<String>,
    segments: &BTreeMap<String, Vec<String>>,
    directories: &BTreeSet<String>,
) -> bool {
    idiom
        .languages
        .iter()
        .any(|language| languages.contains(*language))
        && idiom.groups.iter().enumerate().all(|(index, group)| {
            group.iter().any(|name| {
                if idiom.anchor && index == 0 {
                    directories.contains(*name)
                } else {
                    segments.contains_key(*name)
                }
            })
        })
}
