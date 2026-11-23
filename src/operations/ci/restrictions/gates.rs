//! Cargo documentation and packaging gates, and the environment a run
//! command sees. `RUSTDOCFLAGS` decides whether `cargo doc` denies
//! warnings, and it can come from the workflow, job or step `env:` or from
//! an inline `NAME=value` prefix of the command itself.

use super::super::workflow;
use super::recognize::Found;
use yaml_rust2::Yaml;

/// Environment variables a command inherits, later entries overriding
/// earlier ones. A value that is not a plain scalar is kept as unknown.
#[derive(Clone, Default)]
pub(super) struct Env(Vec<(String, Option<String>)>);

impl Env {
    /// The variables of `mapping` layered over these.
    pub fn overlay(&self, mapping: Option<&Yaml>) -> Self {
        let mut env = self.clone();
        for (name, value) in mapping.and_then(Yaml::as_hash).into_iter().flatten() {
            if let Some(name) = name.as_str() {
                env.set(name, workflow::scalar(value));
            }
        }
        env
    }

    fn set(&mut self, name: &str, value: Option<String>) {
        self.0.retain(|(existing, _)| existing != name);
        self.0.push((name.to_owned(), value));
    }

    fn get(&self, name: &str) -> Variable<'_> {
        match self.0.iter().find(|(existing, _)| existing == name) {
            None => Variable::Unset,
            Some((_, Some(value))) if !value.contains("${{") => Variable::Static(value),
            Some(_) => Variable::Dynamic,
        }
    }
}

/// One environment variable as the workflow text shows it.
enum Variable<'a> {
    Unset,
    /// A `${{ }}` expression or a non-scalar, known only at run time.
    Dynamic,
    Static(&'a str),
}

/// Splits leading `NAME=value` assignments off a shell command and returns
/// the environment it runs with and the command that remains.
pub(super) fn assignments<'a>(inherited: &Env, command: &'a str) -> (Env, &'a str) {
    let mut env = inherited.clone();
    let mut rest = command.trim_start();
    while let Some((name, value, remaining)) = assignment(rest) {
        env.set(name, Some(value));
        rest = remaining.trim_start();
    }
    (env, rest)
}

fn assignment(text: &str) -> Option<(&str, String, &str)> {
    let (name, after) = text.split_once('=')?;
    let mut chars = name.chars();
    let valid = chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|next| next.is_ascii_alphanumeric() || next == '_');
    if !valid {
        return None;
    }
    let (value, rest) = if let Some(quote @ ('"' | '\'')) = after.chars().next() {
        let end = after[1..].find(quote)? + 1;
        (after[1..end].to_owned(), &after[end + 1..])
    } else {
        let end = after.find(char::is_whitespace).unwrap_or(after.len());
        (after[..end].to_owned(), &after[end..])
    };
    // `NAME=value` alone sets a shell variable; only a prefix of a command
    // reaches that command's environment.
    (!rest.trim().is_empty()).then_some((name, value, rest))
}

fn denies_warnings(words: &[&str]) -> bool {
    words.contains(&"-Dwarnings")
        || words
            .windows(2)
            .any(|pair| matches!(pair[0], "-D" | "--deny") && pair[1] == "warnings")
}

/// `cargo doc` and `cargo rustdoc`. Warnings are denied by `RUSTDOCFLAGS`
/// or, for `cargo rustdoc`, by rustdoc arguments after `--`.
pub(super) fn cargo_doc(env: &Env, subcommand: &str, words: &[&str]) -> Found {
    let after_dashes = words
        .iter()
        .position(|word| *word == "--")
        .map_or(&[][..], |index| &words[index + 1..]);
    let detail = match env.get("RUSTDOCFLAGS") {
        _ if subcommand == "rustdoc" && denies_warnings(after_dashes) => {
            "warnings denied (rustdoc -D warnings)"
        }
        Variable::Static(flags)
            if denies_warnings(&flags.split_whitespace().collect::<Vec<_>>()) =>
        {
            "warnings denied (RUSTDOCFLAGS -D warnings)"
        }
        Variable::Static(_) => "RUSTDOCFLAGS set without -D warnings; warnings allowed",
        Variable::Dynamic => "RUSTDOCFLAGS is not a static value; warning policy unknown",
        Variable::Unset => {
            "RUSTDOCFLAGS not set in workflow, job or step env; warning policy unknown"
        }
    };
    Found {
        kind: "cargo_doc",
        detail: detail.to_owned(),
        reliability: "LITERAL_COMMAND",
        ..Found::default()
    }
}

/// `cargo package` builds and verifies the crate unless `--list` (contents
/// only) or `--no-verify` says otherwise.
pub(super) fn cargo_package(words: &[&str]) -> Found {
    let detail = if words.contains(&"--list") || words.contains(&"-l") {
        "package file list only; the crate is not built or verified"
    } else if words.contains(&"--no-verify") {
        "packages the crate without a verification build"
    } else {
        "packages the crate and verifies it builds"
    };
    Found {
        kind: "cargo_package",
        detail: detail.to_owned(),
        reliability: "LITERAL_COMMAND",
        ..Found::default()
    }
}

/// `cargo publish --dry-run` is a packaging check; a real publish is not a
/// check and is not recognised here.
pub(super) fn cargo_publish(words: &[&str]) -> Option<Found> {
    if !words.contains(&"--dry-run") && !words.contains(&"-n") {
        return None;
    }
    let detail = if words.contains(&"--no-verify") {
        "dry-run publish without a verification build; nothing uploaded"
    } else {
        "dry-run publish: packages and verifies the crate; nothing uploaded"
    };
    Some(Found {
        kind: "cargo_publish_dry_run",
        detail: detail.to_owned(),
        reliability: "LITERAL_COMMAND",
        ..Found::default()
    })
}

#[cfg(test)]
mod tests {
    use super::{Env, assignments, cargo_doc};
    use yaml_rust2::YamlLoader;

    fn yaml(text: &str) -> yaml_rust2::Yaml {
        YamlLoader::load_from_str(text).unwrap().remove(0)
    }

    #[test]
    fn rustdocflags_from_env_or_prefix_decide_the_doc_gate() {
        let words = ["cargo", "doc", "--no-deps"];
        let none = Env::default();
        assert!(cargo_doc(&none, "doc", &words).detail.contains("not set"));
        let job = none.overlay(Some(&yaml("RUSTDOCFLAGS: -D warnings")));
        assert!(
            cargo_doc(&job, "doc", &words)
                .detail
                .starts_with("warnings denied")
        );
        let step = job.overlay(Some(&yaml("RUSTDOCFLAGS: --cfg docsrs")));
        assert!(
            cargo_doc(&step, "doc", &words)
                .detail
                .contains("without -D")
        );
        let dynamic = none.overlay(Some(&yaml("RUSTDOCFLAGS: ${{ env.FLAGS }}")));
        assert!(
            cargo_doc(&dynamic, "doc", &words)
                .detail
                .contains("not a static value")
        );
        let (env, rest) = assignments(&none, "RUSTDOCFLAGS=\"-D warnings\" cargo doc --no-deps");
        assert_eq!(rest, "cargo doc --no-deps");
        assert!(
            cargo_doc(&env, "doc", &words)
                .detail
                .starts_with("warnings denied")
        );
        let (env, rest) = assignments(&none, "A=1 RUSTDOCFLAGS=-Dwarnings cargo doc");
        assert_eq!(rest, "cargo doc");
        assert!(
            cargo_doc(&env, "doc", &words)
                .detail
                .starts_with("warnings denied")
        );
        let (_, rest) = assignments(&none, "VERSION=\"$(cargo metadata)\"");
        assert_eq!(rest, "VERSION=\"$(cargo metadata)\"");
    }
}
