//! String keys that open a match or switch arm: the table a dispatch function
//! routes a name through to its handler.

use weavatrix_graph::SourceSpan;

/// The arms of one function body: the 1-based line each keyed arm opens on,
/// with its keys, in source order.
pub(super) struct Arms {
    arms: Vec<(u32, Vec<String>)>,
    end: u32,
}

impl Arms {
    /// Every keyed arm between the first and the last line of `span`.
    pub(super) fn of(text: &str, span: &SourceSpan) -> Self {
        let start = span.start.line.max(1);
        let end = span.end.line.max(start);
        let arms = text
            .lines()
            .zip(1_u32..)
            .skip_while(|(_, line)| *line < start)
            .take_while(|(_, line)| *line <= end)
            .filter_map(|(source, line)| {
                let keys = arm_keys(source);
                (!keys.is_empty()).then_some((line, keys))
            })
            .collect();
        Self { arms, end }
    }

    pub(super) fn len(&self) -> usize {
        self.arms.len()
    }

    /// The keys of the arm a line belongs to: the last arm opened at or above
    /// it. A line before the first arm or after the body belongs to none.
    pub(super) fn keys_at(&self, line: u32) -> Option<&[String]> {
        self.arm_at(line).map(|index| self.arms[index].1.as_slice())
    }

    /// The position of the arm a line belongs to, for counting how many arms
    /// hold a call.
    pub(super) fn arm_at(&self, line: u32) -> Option<usize> {
        if line > self.end {
            return None;
        }
        self.arms
            .partition_point(|(start, _)| *start <= line)
            .checked_sub(1)
    }
}

/// The keys a line opens an arm with: `"a" | "b" =>` (Rust, Scala),
/// `case "a":` and `case "a", "b":` (C family, Go, Python), `"a" ->`
/// (Kotlin), `when "a"` (Ruby). Any other line, a JSON-like `"a": value`
/// included, opens none.
pub(super) fn arm_keys(line: &str) -> Vec<String> {
    let mut rest = line.trim_start();
    let mut keyword = false;
    for prefix in ["case ", "when "] {
        if let Some(after) = rest.strip_prefix(prefix) {
            rest = after.trim_start();
            keyword = true;
            break;
        }
    }
    let mut keys = Vec::new();
    while let Some((key, after)) = literal(rest) {
        keys.push(key.to_owned());
        rest = after.trim_start();
        if let Some(after) = rest.strip_prefix('|').or_else(|| rest.strip_prefix(',')) {
            rest = after.trim_start();
            continue;
        }
        if keyword && let Some(after) = rest.strip_prefix(':') {
            // `case "a": case "b":` stacks two labels on one line.
            match after.trim_start().strip_prefix("case ") {
                Some(next) => {
                    rest = next.trim_start();
                    continue;
                }
                None => return keys,
            }
        }
        break;
    }
    let opens = rest.starts_with("=>")
        || rest.starts_with("->")
        || (keyword && (rest.is_empty() || rest.starts_with("then")));
    if keys.is_empty() || !opens {
        return Vec::new();
    }
    keys
}

/// A quoted name at the start of `text` and the text after it. A key has at
/// least three characters, one of them a letter, and no space or escape, so a
/// character match (`'a' =>`) or a sentence is no dispatch key.
fn literal(text: &str) -> Option<(&str, &str)> {
    let quote = text
        .chars()
        .next()
        .filter(|ch| matches!(ch, '"' | '\'' | '`'))?;
    let body = &text[1..];
    let end = body.find(quote)?;
    let key = &body[..end];
    let plain = key.len() >= 3
        && key.chars().any(char::is_alphabetic)
        && key.chars().all(|ch| !ch.is_whitespace() && ch != '\\');
    plain.then(|| (key, &body[end + 1..]))
}

#[cfg(test)]
mod tests {
    use super::arm_keys;

    #[test]
    fn match_and_switch_arms_open_with_their_keys() {
        assert_eq!(
            arm_keys("        \"find_duplicates\" => health::duplicates(state, arguments),"),
            ["find_duplicates"]
        );
        assert_eq!(
            arm_keys("\"get_community\" | \"list_communities\" => graph::communities(s, a),"),
            ["get_community", "list_communities"]
        );
        assert_eq!(arm_keys("    case 'alpha': return alpha(args);"), ["alpha"]);
        assert_eq!(
            arm_keys("case \"alpha\": case \"beta\":"),
            ["alpha", "beta"]
        );
        assert_eq!(arm_keys("case \"alpha\", \"beta\":"), ["alpha", "beta"]);
        assert_eq!(arm_keys("\"alpha\" -> runAlpha()"), ["alpha"]);
        assert_eq!(arm_keys("when \"alpha\""), ["alpha"]);
    }

    #[test]
    fn literals_that_open_no_arm_are_not_keys() {
        assert!(arm_keys("\"status\": \"COMPLETE\",").is_empty());
        assert!(arm_keys("let name = \"alpha\";").is_empty());
        assert!(arm_keys("'a' => 1,").is_empty());
        assert!(arm_keys("\"two words\" => 1,").is_empty());
        assert!(arm_keys("_ => Err(format!(\"unknown tool: {name}\")),").is_empty());
    }
}
