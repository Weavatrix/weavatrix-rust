//! Line-level Rust source checks behind the seed limits. They only decide
//! whether a line names the seed in a call or a `use` import; comments,
//! string literals and declarations never count.

/// Lines (1-based) of `text` that call `name`, see [`calls_by_name`].
pub(super) fn call_lines(text: &str, name: &str, method: bool) -> Vec<u32> {
    numbered(text)
        .filter(|(_, line)| calls_by_name(line, name, method))
        .map(|(number, _)| number)
        .collect()
}

/// Lines (1-based) of `text` inside a `use` declaration that name `name`.
pub(super) fn use_lines(text: &str, name: &str) -> Vec<u32> {
    let mut inside = false;
    let mut lines = Vec::new();
    for (number, line) in numbered(text) {
        let code = code_part(line);
        let trimmed = code.trim_start();
        if !inside {
            let declaration = trimmed.strip_prefix("pub").map_or(trimmed, |rest| {
                rest.trim_start_matches(|c| c != ' ').trim_start()
            });
            inside = declaration.starts_with("use ");
        }
        if inside {
            if names_word(code, name) {
                lines.push(number);
            }
            if code.contains(';') {
                inside = false;
            }
        }
    }
    lines
}

fn numbered(text: &str) -> impl Iterator<Item = (u32, &str)> {
    text.lines()
        .enumerate()
        .filter_map(|(offset, line)| Some((u32::try_from(offset + 1).ok()?, line)))
}

fn is_ident(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

/// Whether `code` holds `name` as a whole identifier outside a string.
fn names_word(code: &str, name: &str) -> bool {
    occurrences(code, name)
        .any(|(before, after)| !after.starts_with(is_ident) && !in_string(before))
}

/// Each occurrence of `name` not preceded by an identifier character, as the
/// text before and after it.
fn occurrences<'a>(code: &'a str, name: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> {
    code.match_indices(name)
        .filter(move |(start, _)| !name.is_empty() && !code[..*start].ends_with(is_ident))
        .map(move |(start, _)| (&code[..start], &code[start + name.len()..]))
}

/// Whether a Rust source line calls `name`: a free function unqualified or
/// through `self::`, `super::` or `Self::`; a method through `self.` or
/// `Self::`.
pub(super) fn calls_by_name(line: &str, name: &str, method: bool) -> bool {
    let trimmed = line.trim_start();
    if trimmed.starts_with("/*") || trimmed.starts_with('*') {
        return false;
    }
    occurrences(code_part(line), name).any(|(before, after)| {
        let qualified = if method {
            before.ends_with("self.") || before.ends_with("Self::")
        } else {
            !before.ends_with('.')
                && (!before.ends_with("::")
                    || ["self::", "super::", "Self::"]
                        .iter()
                        .any(|prefix| before.ends_with(prefix)))
        };
        qualified && after.trim_start().starts_with('(') && !in_string(before) && !declares(before)
    })
}

/// `fn name(` declares rather than calls.
fn declares(before: &str) -> bool {
    before
        .trim_end()
        .strip_suffix("fn")
        .is_some_and(|rest| !rest.ends_with(is_ident))
}

/// The line up to a `//` comment that is not inside a string literal.
fn code_part(line: &str) -> &str {
    line.match_indices("//")
        .find(|(at, _)| !in_string(&line[..*at]))
        .map_or(line, |(at, _)| &line[..at])
}

/// Whether the end of `before` lies inside a string literal.
fn in_string(before: &str) -> bool {
    let mut quoted = false;
    let mut escaped = false;
    let mut previous = '\0';
    for character in before.chars() {
        if quoted {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                quoted = false;
            }
        } else if character == '"' && previous != '\'' {
            quoted = true;
        }
        previous = character;
    }
    quoted
}

#[cfg(test)]
mod tests {
    use super::{calls_by_name, use_lines};

    #[test]
    fn only_call_shaped_code_occurrences_count() {
        assert!(calls_by_name(
            "    similarity_permille(&json!({}))",
            "similarity_permille",
            false
        ));
        assert!(calls_by_name("x = super::run (1);", "run", false));
        assert!(calls_by_name("let s = self.snapshot();", "snapshot", true));
        assert!(!calls_by_name("pub fn run(args: &Value) {", "run", false));
        assert!(!calls_by_name("use super::run;", "run", false));
        assert!(!calls_by_name("    // run(1) is documented", "run", false));
        assert!(!calls_by_name("let text = \"run(1)\";", "run", false));
        assert!(!calls_by_name("state.run(1)", "run", false));
        assert!(!calls_by_name("other::run(1)", "run", false));
        assert!(!calls_by_name("rerun(1)", "run", false));
        assert!(!calls_by_name("run_all(1)", "run", false));
        assert!(!calls_by_name("graph.snapshot()", "snapshot", true));
        assert!(calls_by_name("f(\"//\", run(2))", "run", false));
    }

    #[test]
    fn use_declarations_are_read_across_lines() {
        let text = "use crate::a::{\n    other,\n    run,\n};\npub(crate) use b::run as go;\nfn x() { run(); }\n// use c::run;\nuse d::runner;\n";
        assert_eq!(use_lines(text, "run"), vec![3, 5]);
    }
}
