//! The `.gitattributes` assignments that decide line-ending conversion of a
//! worktree file: `text`, `eol`, legacy `crlf` and the `binary` macro, from
//! every `.gitattributes` on the path and `info/attributes`.
//!
//! Only what the clean filter needs is read. Custom macros other than
//! `binary` and `core.attributesFile` are not followed, so a repository that
//! depends on them falls back to `core.autocrlf` for those paths.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Assign {
    Set,
    Unset,
    /// `!name`: back to unspecified, as if no earlier line had named it.
    Unspecified,
    Value(String),
}

struct Rule {
    pattern: String,
    /// The pattern names a basename and matches at any depth below its file.
    basename: bool,
    assignments: Vec<(String, Assign)>,
}

/// Lazily loaded attribute files of one worktree.
pub(super) struct Attributes {
    root: PathBuf,
    info: Vec<Rule>,
    directories: BTreeMap<String, Vec<Rule>>,
}

impl Attributes {
    pub(super) fn new(root: &Path, common_dir: &Path) -> Self {
        let info = std::fs::read_to_string(common_dir.join("info").join("attributes"))
            .map(|text| parse(&text))
            .unwrap_or_default();
        Self {
            root: root.to_path_buf(),
            info,
            directories: BTreeMap::new(),
        }
    }

    /// The final `text`, `eol` and `crlf` assignments for a repository path.
    pub(super) fn lookup(&mut self, path: &str) -> BTreeMap<String, Assign> {
        let mut directories = vec![String::new()];
        let mut prefix = String::new();
        let parts = path.split('/').collect::<Vec<_>>();
        for part in &parts[..parts.len().saturating_sub(1)] {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            directories.push(prefix.clone());
        }
        let mut result = BTreeMap::new();
        // Shallow files first, the path's own directory next, info/attributes last:
        // a later assignment overrides an earlier one, as in Git.
        for directory in &directories {
            let root = self.root.clone();
            let rules = self
                .directories
                .entry(directory.clone())
                .or_insert_with(|| {
                    let file = root.join(directory).join(".gitattributes");
                    std::fs::read_to_string(file)
                        .map(|text| parse(&text))
                        .unwrap_or_default()
                });
            let relative = if directory.is_empty() {
                path
            } else {
                &path[directory.len() + 1..]
            };
            apply(rules, relative, &mut result);
        }
        apply(&self.info, path, &mut result);
        result
    }
}

fn apply(rules: &[Rule], relative: &str, result: &mut BTreeMap<String, Assign>) {
    let name = relative.rsplit('/').next().unwrap_or(relative);
    for rule in rules {
        let subject = if rule.basename { name } else { relative };
        if wildmatch(rule.pattern.as_bytes(), subject.as_bytes()) {
            for (attribute, assign) in &rule.assignments {
                result.insert(attribute.clone(), assign.clone());
            }
        }
    }
}

fn parse(text: &str) -> Vec<Rule> {
    let mut rules = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("[attr]") {
            continue;
        }
        let mut fields = line.split_whitespace();
        let Some(pattern) = fields.next() else {
            continue;
        };
        // A negated or directory pattern never names a file's attributes.
        if pattern.starts_with('!') || pattern.ends_with('/') {
            continue;
        }
        let basename = !pattern.contains('/');
        let mut assignments = Vec::new();
        for field in fields {
            if field == "binary" {
                assignments.push(("text".to_owned(), Assign::Unset));
            } else if let Some(name) = field.strip_prefix('-') {
                assignments.push((name.to_owned(), Assign::Unset));
            } else if let Some(name) = field.strip_prefix('!') {
                assignments.push((name.to_owned(), Assign::Unspecified));
            } else if let Some((name, value)) = field.split_once('=') {
                assignments.push((name.to_owned(), Assign::Value(value.to_owned())));
            } else {
                assignments.push((field.to_owned(), Assign::Set));
            }
        }
        rules.push(Rule {
            pattern: pattern.trim_start_matches('/').to_owned(),
            basename,
            assignments,
        });
    }
    rules
}

/// Git's `wildmatch` with `WM_PATHNAME`: `*` and `?` stop at `/`, a `**`
/// segment spans directories, `[...]` is a byte class.
pub(super) fn wildmatch(pattern: &[u8], text: &[u8]) -> bool {
    match pattern.first() {
        None => text.is_empty(),
        Some(b'*') if pattern.get(1) == Some(&b'*') => {
            let rest = pattern[2..].strip_prefix(b"/").unwrap_or(&pattern[2..]);
            (0..=text.len()).any(|skip| {
                (skip == 0 || text[skip - 1] == b'/' || rest.is_empty())
                    && wildmatch(rest, &text[skip..])
            })
        }
        Some(b'*') => (0..=text.len())
            .take_while(|skip| *skip == 0 || text[skip - 1] != b'/')
            .any(|skip| wildmatch(&pattern[1..], &text[skip..])),
        Some(b'?') => {
            text.first().is_some_and(|byte| *byte != b'/') && wildmatch(&pattern[1..], &text[1..])
        }
        Some(b'[') => match class(pattern, text.first().copied()) {
            Some((true, next)) => wildmatch(&pattern[next..], &text[1..]),
            Some((false, _)) => false,
            None => text.first() == Some(&b'[') && wildmatch(&pattern[1..], &text[1..]),
        },
        Some(b'\\') if pattern.len() > 1 => {
            text.first() == Some(&pattern[1]) && wildmatch(&pattern[2..], &text[1..])
        }
        Some(byte) => text.first() == Some(byte) && wildmatch(&pattern[1..], &text[1..]),
    }
}

/// Whether `byte` is in the class at the start of `pattern`, and where the
/// class ends; `None` for an unterminated class.
fn class(pattern: &[u8], byte: Option<u8>) -> Option<(bool, usize)> {
    let mut index = 1;
    let negated = matches!(pattern.get(index), Some(b'!' | b'^'));
    if negated {
        index += 1;
    }
    let mut matched = false;
    let mut first = true;
    while let Some(&current) = pattern.get(index) {
        if current == b']' && !first {
            let hit = byte.is_some_and(|byte| byte != b'/') && matched != negated;
            return Some((hit, index + 1));
        }
        first = false;
        if pattern.get(index + 1) == Some(&b'-')
            && pattern.get(index + 2).is_some_and(|end| *end != b']')
        {
            let end = pattern[index + 2];
            matched |= byte.is_some_and(|byte| (current..=end).contains(&byte));
            index += 3;
        } else {
            matched |= byte == Some(current);
            index += 1;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{parse, wildmatch};

    #[test]
    fn wildmatch_follows_pathname_rules() {
        assert!(wildmatch(b"*.rs", b"lib.rs"));
        assert!(!wildmatch(b"*.rs", b"src/lib.rs"));
        assert!(wildmatch(b"src/**/*.rs", b"src/a/b/lib.rs"));
        assert!(wildmatch(b"src/**/*.rs", b"src/lib.rs"));
        assert!(wildmatch(b"**/gen/*", b"a/gen/x.js"));
        assert!(wildmatch(b"docs/**", b"docs/a/b.md"));
        assert!(wildmatch(b"*.[ch]", b"main.c"));
        assert!(!wildmatch(b"*.[!ch]", b"main.c"));
        assert!(wildmatch(b"*", b"anything"));
    }

    #[test]
    fn attribute_lines_keep_order_and_expand_binary() {
        let rules = parse("* text=auto eol=lf\n*.png binary\n/docs/*.md -text\n");
        assert_eq!(rules.len(), 3);
        assert!(rules[0].basename);
        assert!(!rules[2].basename);
        assert_eq!(rules[2].pattern, "docs/*.md");
        assert_eq!(rules[1].assignments[0].0, "text");
    }
}
