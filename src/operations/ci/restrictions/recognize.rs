use super::super::workflow::Step;
use crate::operations::build::BuildModel;

#[derive(Default)]
pub(super) struct Found {
    pub kind: &'static str,
    pub detail: String,
    pub target: Option<String>,
    pub target_exists: Option<bool>,
    pub package: Option<String>,
    pub manifest_path: Option<String>,
    pub reliability: &'static str,
    pub source_text: String,
    /// Cargo target kinds a `cargo test` builds besides a named `--test`.
    pub target_kinds: Vec<&'static str>,
}

/// Every literal check of a run step. Each `&&`- or `;`-separated command
/// of a line is recognised; the evidence span stays the whole line.
pub(super) fn in_step(build: Option<(&BuildModel, Option<&str>)>, step: &Step) -> Vec<Found> {
    let Some(command) = step.command.as_deref() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for line in command.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        for segment in super::shell::segments(line) {
            if segment.starts_with("echo ") || segment.starts_with("printf ") {
                continue;
            }
            let executable = segment.strip_prefix("if ").unwrap_or(segment);
            let words = executable.split_whitespace().collect::<Vec<_>>();
            let Some(first) = words.first() else { continue };
            if *first == "cargo" {
                cargo(build, executable, &words, &mut found);
            } else if matches!(*first, "npm" | "npm.cmd" | "pnpm" | "yarn") {
                npm(&words, &mut found);
            } else if *first == "npx" {
                javascript(&words, &mut found);
            } else if matches!(*first, "go" | "weavatrix" | "weavatrix-rust") {
                other(&words, &mut found);
            }
        }
        for item in &mut found {
            if item.source_text.is_empty() {
                line.clone_into(&mut item.source_text);
            }
        }
    }
    found
}

fn other(words: &[&str], found: &mut Vec<Found>) {
    let kind = match words {
        ["go", "test", ..] => "go_test",
        ["go", "vet", ..] => "go_vet",
        [
            "weavatrix" | "weavatrix-rust",
            "tool",
            "verify_architecture",
            ..,
        ] => "architecture_verification",
        _ => return,
    };
    found.push(Found {
        kind,
        detail: "literal check invocation".to_owned(),
        target: None,
        target_exists: None,
        package: None,
        manifest_path: None,
        reliability: "LITERAL_COMMAND",
        ..Found::default()
    });
}

fn javascript(words: &[&str], found: &mut Vec<Found>) {
    let Some(tool) = words.get(1) else { return };
    let kind = match *tool {
        "tsc" if words.contains(&"--noEmit") => "typescript_typecheck",
        "eslint" => "eslint",
        "vitest" if words.contains(&"run") => "vitest",
        "jest" => "jest",
        _ => return,
    };
    found.push(Found {
        kind,
        detail: format!("literal {tool} invocation"),
        target: None,
        target_exists: None,
        package: None,
        manifest_path: None,
        reliability: "LITERAL_COMMAND",
        ..Found::default()
    });
}

fn cargo(
    build: Option<(&BuildModel, Option<&str>)>,
    line: &str,
    words: &[&str],
    found: &mut Vec<Found>,
) {
    let subcommand = words.iter().skip(1).find(|word| !word.starts_with('-'));
    match subcommand.copied() {
        Some("fmt") if words.contains(&"--check") => found.push(Found {
            kind: "rustfmt_check",
            detail: "cargo fmt --check".to_owned(),
            target: None,
            target_exists: None,
            package: None,
            manifest_path: None,
            reliability: "LITERAL_COMMAND",
            ..Found::default()
        }),
        Some("clippy") => found.push(Found {
            kind: "clippy",
            detail: if words.windows(2).any(|pair| pair == ["-D", "warnings"]) {
                "warnings denied".to_owned()
            } else {
                "Clippy invocation; warning policy unknown".to_owned()
            },
            target: None,
            target_exists: None,
            package: None,
            manifest_path: None,
            reliability: "LITERAL_COMMAND",
            ..Found::default()
        }),
        Some("test") => cargo_test(build, words, found),
        Some("llvm-cov") => {
            let threshold = words
                .windows(2)
                .find(|pair| pair[0] == "--fail-under-lines")
                .map(|pair| pair[1]);
            let exclusions = words
                .windows(2)
                .find(|pair| pair[0] == "--ignore-filename-regex")
                .map(|pair| pair[1].trim_matches(['\'', '"']));
            if let Some(threshold) = threshold {
                found.push(Found {
                    kind: "line_coverage_threshold",
                    detail: format!(
                        "configured line threshold {threshold}; exclusions {}",
                        exclusions.unwrap_or("none declared")
                    ),
                    target: None,
                    target_exists: None,
                    package: None,
                    manifest_path: None,
                    reliability: "LITERAL_COMMAND",
                    ..Found::default()
                });
            }
        }
        Some("tree") if line.contains("grep -Eq '^(mcport|notify) '") => found.push(Found {
            kind: "forbidden_transport_dependency",
            detail: "declared cargo-tree check; anchored grep misses tree glyphs".to_owned(),
            target: None,
            target_exists: None,
            package: None,
            manifest_path: None,
            reliability: "KNOWN_COUNTEREXAMPLE",
            ..Found::default()
        }),
        Some("audit") => found.push(Found {
            kind: "cargo_audit",
            detail: "configured dependency audit command; result not observed".to_owned(),
            target: None,
            target_exists: None,
            package: None,
            manifest_path: None,
            reliability: "LITERAL_COMMAND",
            ..Found::default()
        }),
        _ => {}
    }
}

fn cargo_test(build: Option<(&BuildModel, Option<&str>)>, words: &[&str], found: &mut Vec<Found>) {
    let option = |names: &[&str]| {
        words.windows(2).find_map(|pair| {
            names
                .contains(&pair[0])
                .then(|| pair[1].trim_matches(['\'', '"']).to_owned())
        })
    };
    let target = option(&["--test"]);
    let package = option(&["-p", "--package"]);
    let manifest_path = option(&["--manifest-path"]);
    let exists = target.as_ref().and_then(|target| {
        build.map(|(model, working)| {
            model.target_exists(
                "test",
                target,
                working,
                package.as_deref(),
                manifest_path.as_deref(),
            )
        })
    });
    found.push(Found {
        kind: "cargo_test",
        detail: if words.contains(&"--all-features") {
            "all features".to_owned()
        } else if words.contains(&"--no-default-features") {
            "no default features".to_owned()
        } else {
            "default feature selection".to_owned()
        },
        target_kinds: cargo_test_kinds(words, target.is_some()),
        target,
        target_exists: exists,
        package,
        manifest_path,
        reliability: "LITERAL_COMMAND",
        ..Found::default()
    });
}

/// The target kinds `cargo test` compiles. Selection flags name them;
/// without any, Cargo builds the library and binary unit tests, the
/// integration tests, and the examples. `--test NAME` selects that test,
/// which the caller carries as the named target; `--bin`, `--bench` and
/// `--example` with a name select one target this list does not claim.
fn cargo_test_kinds(words: &[&str], named_test: bool) -> Vec<&'static str> {
    let mut kinds = Vec::new();
    let mut explicit = named_test;
    for word in words {
        let selected: &[&'static str] = match *word {
            "--all-targets" => &["lib", "bin", "test", "bench", "example"],
            "--lib" | "--doc" => &["lib"],
            "--bins" => &["bin"],
            "--tests" => &["lib", "bin", "test"],
            "--benches" => &["bench"],
            "--examples" => &["example"],
            "--bin" | "--bench" | "--example" => {
                explicit = true;
                &[]
            }
            _ => &[],
        };
        explicit |= !selected.is_empty();
        kinds.extend_from_slice(selected);
    }
    if !explicit {
        kinds.extend(["lib", "bin", "test", "example"]);
    }
    kinds.sort_unstable();
    kinds.dedup();
    kinds
}

fn npm(words: &[&str], found: &mut Vec<Found>) {
    let Some(command) = words.get(1) else { return };
    let script = if *command == "run" {
        words.get(2).copied()
    } else if matches!(*command, "test" | "lint") {
        Some(*command)
    } else {
        None
    };
    if let Some(script) = script {
        found.push(Found {
            kind: "npm_script",
            detail: format!("npm script {script}; body unresolved unless locally inspected"),
            target: Some(script.to_owned()),
            target_exists: None,
            package: None,
            manifest_path: None,
            reliability: "WRAPPER_UNRESOLVED",
            ..Found::default()
        });
    }
}
