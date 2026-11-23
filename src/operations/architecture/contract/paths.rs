//! Component path prefixes.
//!
//! A declared component path is a repository-relative prefix that ends on a
//! path-segment boundary: `src/domain` selects `src/domain` itself and every
//! file under `src/domain/`. Spellings that mean the same prefix are
//! normalised once, when the contract is loaded: `\` separators, a leading
//! `./`, repeated `/` and a trailing `/`. A path that cannot be a literal
//! prefix (glob syntax, `..`, an absolute path, an empty path) is left as
//! written so validation names it instead of matching nothing.

use blazingly_json::{Value, json};

/// Rewrites every string in `components[].paths` to its normal spelling.
pub(super) fn normalize(contract: &mut Value) {
    let Some(components) = contract.get_mut("components").and_then(Value::as_array_mut) else {
        return;
    };
    for component in components {
        let Some(paths) = component.get_mut("paths").and_then(Value::as_array_mut) else {
            continue;
        };
        for path in paths {
            let Some(raw) = path.as_str() else {
                continue;
            };
            let normal = normalized(raw);
            if normal != raw {
                *path = json!(normal);
            }
        }
    }
}

pub(super) fn normalized(raw: &str) -> String {
    let mut text = raw.trim().replace('\\', "/");
    while text.contains("//") {
        text = text.replace("//", "/");
    }
    while let Some(rest) = text.strip_prefix("./") {
        text = rest.to_owned();
    }
    while text.len() > 1 && text.ends_with('/') {
        text.pop();
    }
    text
}

/// Whether the normalised prefix selects `file`.
pub(super) fn covers(prefix: &str, file: &str) -> bool {
    file.strip_prefix(prefix)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Why a normalised path cannot be evaluated as a literal prefix.
pub(super) fn problem(path: &str) -> Option<&'static str> {
    if path.is_empty() || path == "." || path == "/" {
        return Some(
            "is empty or names the repository root; list the top-level directories instead",
        );
    }
    if path.contains(['*', '?', '[', ']', '{', '}']) {
        return Some(
            "uses glob syntax, but component paths are literal prefixes; write the directory, \
             or use a rule's fromPath/toPath selector for a pattern",
        );
    }
    let bytes = path.as_bytes();
    if path.starts_with('/') || (bytes.len() > 1 && bytes[1] == b':') {
        return Some("is absolute; component paths are repository-relative");
    }
    if path.split('/').any(|segment| segment == "..") {
        return Some("leaves the repository through `..`");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{covers, normalized, problem};

    #[test]
    fn harmless_spellings_share_one_prefix() {
        for raw in [
            "src/domain",
            "src/domain/",
            "./src/domain",
            "src\\domain",
            " src//domain/ ",
        ] {
            assert_eq!(normalized(raw), "src/domain", "{raw}");
        }
        assert!(covers("src/domain", "src/domain/user.js"));
        assert!(covers("src/domain.js", "src/domain.js"));
        assert!(!covers("src/domain", "src/domains/user.js"));
    }

    #[test]
    fn prefixes_that_cannot_match_literally_are_named() {
        for raw in ["src/domain/**", "", ".", "/src", "C:/src", "../src"] {
            assert!(problem(&normalized(raw)).is_some(), "{raw}");
        }
        assert!(problem("src/domain").is_none());
    }
}
