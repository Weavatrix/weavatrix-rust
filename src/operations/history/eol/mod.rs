//! Whether a worktree file equals a blob after Git's clean conversion.
//!
//! With `core.autocrlf=true` or a `text`/`eol` attribute, a CRLF checkout of
//! an LF blob is unmodified for Git: `add` would store the same bytes. A byte
//! comparison reported every such file as changed. This follows `convert.c`:
//! the attribute (or, without one, `core.autocrlf`) selects binary, text or
//! auto handling, auto leaves binary-looking content and blobs that already
//! hold CRLF alone, and text strips the CR of each CRLF pair.

use super::attributes::{Assign, Attributes};
use std::path::Path;

mod config;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AutoCrlf {
    False,
    True,
    Input,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Binary,
    Text,
    Auto,
}

/// Clean-filter equivalence for the files of one worktree.
pub(super) struct Eol {
    attributes: Attributes,
    autocrlf: AutoCrlf,
}

impl Eol {
    pub(super) fn load(root: &Path, repository: &weavatrix_git::Repository) -> Self {
        Self {
            attributes: Attributes::new(root, repository.common_dir()),
            autocrlf: config::autocrlf(repository.git_dir(), repository.common_dir()),
        }
    }

    /// Whether `git add` of `worktree` at `path` would store exactly `blob`.
    pub(super) fn equivalent(&mut self, path: &str, worktree: &[u8], blob: &[u8]) -> bool {
        if worktree == blob {
            return true;
        }
        let attributes = self.attributes.lookup(path);
        let action = action(&attributes, self.autocrlf);
        cleaned(action, worktree, blob).is_some_and(|cleaned| cleaned == blob)
    }
}

fn action(attributes: &std::collections::BTreeMap<String, Assign>, autocrlf: AutoCrlf) -> Action {
    let decided = |assign: Option<&Assign>| match assign {
        Some(Assign::Set) => Some(Action::Text),
        Some(Assign::Unset) => Some(Action::Binary),
        Some(Assign::Value(value)) if value == "auto" => Some(Action::Auto),
        Some(Assign::Value(value)) if value == "input" => Some(Action::Text),
        _ => None,
    };
    if let Some(action) =
        decided(attributes.get("text")).or_else(|| decided(attributes.get("crlf")))
    {
        return action;
    }
    match attributes.get("eol") {
        Some(Assign::Unset) => return Action::Binary,
        Some(Assign::Value(value)) if value == "lf" || value == "crlf" => return Action::Text,
        _ => {}
    }
    match autocrlf {
        AutoCrlf::True | AutoCrlf::Input => Action::Auto,
        AutoCrlf::False => Action::Binary,
    }
}

/// The bytes Git would store, or `None` when the clean filter keeps them.
fn cleaned(action: Action, worktree: &[u8], blob: &[u8]) -> Option<Vec<u8>> {
    let stats = Stats::gather(worktree);
    if action == Action::Binary || stats.crlf == 0 {
        return None;
    }
    if action == Action::Auto {
        let index = Stats::gather(blob);
        // A binary-looking file, or one whose stored blob already has CRLF,
        // is never converted by `text=auto`.
        if stats.binary() || (index.crlf > 0 && !index.binary()) {
            return None;
        }
    }
    let mut output = Vec::with_capacity(worktree.len());
    for (index, byte) in worktree.iter().enumerate() {
        if *byte == b'\r' && worktree.get(index + 1) == Some(&b'\n') {
            continue;
        }
        output.push(*byte);
    }
    Some(output)
}

#[derive(Default)]
struct Stats {
    nul: usize,
    lone_cr: usize,
    crlf: usize,
    printable: usize,
    nonprintable: usize,
}

impl Stats {
    fn gather(bytes: &[u8]) -> Self {
        let mut stats = Self::default();
        let mut index = 0;
        while index < bytes.len() {
            let byte = bytes[index];
            index += 1;
            match byte {
                b'\r' if bytes.get(index) == Some(&b'\n') => {
                    stats.crlf += 1;
                    index += 1;
                }
                b'\r' => stats.lone_cr += 1,
                b'\n' => {}
                127 => stats.nonprintable += 1,
                0 => {
                    stats.nul += 1;
                    stats.nonprintable += 1;
                }
                8 | 9 | 12 | 27 => stats.printable += 1,
                byte if byte < 32 => stats.nonprintable += 1,
                _ => stats.printable += 1,
            }
        }
        // A trailing Ctrl-Z (DOS end of file) does not make text binary.
        if bytes.last() == Some(&0x1a) {
            stats.nonprintable = stats.nonprintable.saturating_sub(1);
        }
        stats
    }

    const fn binary(&self) -> bool {
        self.lone_cr > 0 || self.nul > 0 || (self.printable >> 7) < self.nonprintable
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, cleaned};

    #[test]
    fn text_and_auto_strip_the_cr_of_each_crlf_pair() {
        let blob = b"a\nb\n";
        assert_eq!(
            cleaned(Action::Text, b"a\r\nb\r\n", blob).as_deref(),
            Some(&blob[..])
        );
        assert_eq!(
            cleaned(Action::Auto, b"a\r\nb\r\n", blob).as_deref(),
            Some(&blob[..])
        );
        assert_eq!(cleaned(Action::Binary, b"a\r\nb\r\n", blob), None);
    }

    #[test]
    fn auto_keeps_binary_content_and_crlf_blobs() {
        assert_eq!(cleaned(Action::Auto, b"a\r\n\0", b"a\n\0"), None);
        assert_eq!(cleaned(Action::Auto, b"a\rb\r\n", b"a\rb\n"), None);
        assert_eq!(cleaned(Action::Auto, b"a\r\nb\r\n", b"a\r\nb\n"), None);
        assert_eq!(
            cleaned(Action::Text, b"a\rb\r\n", b"a\rb\n").as_deref(),
            Some(&b"a\rb\n"[..])
        );
    }

    #[test]
    fn a_real_edit_is_not_hidden_by_conversion() {
        let converted = cleaned(Action::Auto, b"a\r\nc\r\n", b"a\nb\n").unwrap();
        assert_ne!(converted, b"a\nb\n");
    }
}
