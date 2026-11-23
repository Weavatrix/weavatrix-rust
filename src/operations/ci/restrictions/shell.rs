//! What a run step's shell text leaves unevaluated. A `${{ }}` expression
//! is only known at run time, and shell control flow can skip or soften a
//! check; both stay explicit unknowns instead of disappearing.

use super::super::workflow::Step;

const CONTROL_WORDS: &[&str] = &[
    "if", "elif", "else", "then", "fi", "for", "while", "until", "case", "esac", "do", "done",
    "select", "[[", "[", "test",
];

/// Records the unknowns of one run step under its restriction id prefix.
pub(super) fn step_unknowns(step: &Step, id: &str, unresolved: &mut Vec<String>) {
    let Some(command) = step.command.as_deref() else {
        return;
    };
    let lines = || {
        command.lines().map(str::trim).filter(|line| {
            !line.is_empty()
                && !line.starts_with('#')
                && !line.starts_with("echo ")
                && !line.starts_with("printf ")
        })
    };
    if lines().any(|line| line.contains("${{")) {
        unresolved.push(format!("{id}: dynamic command expression not evaluated"));
    }
    if lines().any(control_flow) {
        unresolved.push(format!("{id}: shell control flow not evaluated"));
    }
}

/// A control keyword leads one of the line's commands, or `||` runs a
/// fallback other than `true`/`:` (those only soften, which the failure
/// effect already reports).
fn control_flow(line: &str) -> bool {
    segments(line).any(|segment| {
        segment
            .split_whitespace()
            .next()
            .is_some_and(|word| CONTROL_WORDS.contains(&word))
    }) || line
        .split("||")
        .skip(1)
        .any(|fallback| !matches!(fallback.trim(), "true" | ":"))
}

/// The `&&`- and `;`-separated commands of one line, trimmed.
pub(super) fn segments(line: &str) -> impl Iterator<Item = &str> {
    line.split("&&")
        .flat_map(|part| part.split(';'))
        .map(str::trim)
        .filter(|segment| !segment.is_empty())
}

#[cfg(test)]
mod tests {
    use super::{control_flow, segments};

    #[test]
    fn control_flow_and_segments_follow_the_shell_text() {
        assert!(control_flow("if [ -f Makefile ]; then make test; fi"));
        assert!(control_flow("[[ \"$A\" == b ]] || { echo no; exit 1; }"));
        assert!(!control_flow("cargo test || true"));
        assert!(!control_flow("npm run lint && npm run test"));
        assert_eq!(
            segments("npm run lint && npm run test; echo done").collect::<Vec<_>>(),
            ["npm run lint", "npm run test", "echo done"]
        );
    }
}
