use super::value::span_for;
use crate::model::Diagnostic;

pub(super) const MAX_DEPTH: usize = 64;
pub(super) const MAX_NODES: usize = 20_000;

pub(super) struct Parser<'a> {
    pub path: &'a str,
    pub raw: &'a str,
    pub pos: usize,
    pub nodes: usize,
}

impl Parser<'_> {
    pub(super) fn next_content_indent(&self) -> Option<(usize, usize)> {
        let mut index = self.pos;
        if index < self.raw.len() && !at_line_start(self.raw, index) {
            let line_end = line_end(self.raw, index);
            let rest = &self.raw[index..line_end];
            if !rest.trim().is_empty() && !rest.trim_start().starts_with('#') {
                return Some((column_at(self.raw, index), index));
            }
            index = if line_end < self.raw.len() {
                line_end + 1
            } else {
                return None;
            };
        }
        while index < self.raw.len() {
            let line_end = line_end(self.raw, index);
            let line = &self.raw[index..line_end];
            let trimmed = line.trim_start();
            if !trimmed.is_empty() && !trimmed.starts_with('#') {
                return Some((line.len() - trimmed.len(), index));
            }
            index = if line_end < self.raw.len() {
                line_end + 1
            } else {
                return None;
            };
        }
        None
    }

    pub(super) fn skip_separators(&mut self) {
        self.skip_blank();
        if self.starts_with("---") {
            self.pos += 3;
            self.skip_to_eol();
            self.consume('\n');
        }
    }

    pub(super) fn skip_blank(&mut self) {
        while let Some((indent, start)) = self.next_content_indent() {
            if start > self.pos {
                self.pos = start + indent;
                return;
            }
            if start == self.pos {
                if at_line_start(self.raw, start) {
                    self.pos = start + indent;
                }
                return;
            }
            self.pos = start + 1;
        }
        self.pos = self.raw.len();
    }

    pub(super) fn skip_to_content(&mut self) {
        if let Some((indent, start)) = self.next_content_indent() {
            self.pos = if at_line_start(self.raw, start) {
                start + indent
            } else {
                start
            };
        }
    }

    pub(super) fn skip_to_eol(&mut self) {
        if let Some(offset) = self.raw[self.pos..].find('\n') {
            self.pos += offset;
        } else {
            self.pos = self.raw.len();
        }
    }

    pub(super) fn skip_spaces(&mut self) {
        while self.peek() == Some(' ') || self.peek() == Some('\t') {
            self.pos += 1;
        }
    }

    pub(super) fn skip_bom(&mut self) {
        if self.raw.starts_with('\u{feff}') {
            self.pos = '\u{feff}'.len_utf8();
        }
    }

    pub(super) fn consume(&mut self, expected: char) -> bool {
        if self.peek() == Some(expected) {
            self.pos += expected.len_utf8();
            true
        } else {
            false
        }
    }

    pub(super) fn starts_with(&self, prefix: &str) -> bool {
        self.raw[self.pos..].starts_with(prefix)
    }

    pub(super) fn peek(&self) -> Option<char> {
        self.raw[self.pos..].chars().next()
    }

    pub(super) fn at_line_end(&self) -> bool {
        matches!(self.peek(), None | Some('\n' | '#'))
    }

    pub(super) fn line_tail_is_item(&self) -> bool {
        self.raw[self.pos..].starts_with("-\n") || self.raw[self.pos..] == *"-"
    }

    /// A sequence item such as `- id: start` opens a mapping on its own line.
    /// A quoted scalar opens one only when its closing quote is followed by
    /// `: `; a colon inside the quotes (`"note: x"`, `'10:30'`) is text.
    pub(super) fn looks_like_mapping_start(&self) -> bool {
        let line = self.raw[self.pos..].split('\n').next().unwrap_or("");
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            return false;
        }
        if trimmed.starts_with(['\'', '"']) {
            let Some(end) = quoted_len(trimmed) else {
                return false;
            };
            return trimmed[end..]
                .trim_start_matches([' ', '\t'])
                .strip_prefix(':')
                .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\t']));
        }
        let Some((key, rest)) = trimmed.split_once(':') else {
            return false;
        };
        !key.is_empty() && (rest.is_empty() || rest.starts_with([' ', '\t']))
    }

    pub(super) fn budget(&mut self, depth: usize) -> Result<(), Diagnostic> {
        self.nodes += 1;
        if depth > MAX_DEPTH || self.nodes > MAX_NODES {
            return Err(self.error("YAML nesting or node budget exceeded"));
        }
        Ok(())
    }

    /// A parse failure names the file and the line it stopped on.
    pub(super) fn error(&self, message: impl Into<String>) -> Diagnostic {
        let at = self.pos.min(self.raw.len());
        let span = span_for(self.path, self.raw, at, at.saturating_add(1));
        Diagnostic {
            code: "yaml.limit".into(),
            message: format!(
                "{}:{}:{}: {}",
                self.path,
                span.start.line,
                span.start.column,
                message.into()
            ),
            span: Some(span),
        }
    }
}

/// Byte length of the quoted scalar that starts `text`, closing quote
/// included. Double quotes honour `\` escapes and single quotes `''`.
fn quoted_len(text: &str) -> Option<usize> {
    let mut chars = text.char_indices().peekable();
    let (_, quote) = chars.next()?;
    let mut escaped = false;
    while let Some((index, character)) = chars.next() {
        if quote == '"' {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                return Some(index + 1);
            }
        } else if character == '\'' {
            if chars.peek().map(|(_, next)| *next) == Some('\'') {
                chars.next();
                continue;
            }
            return Some(index + 1);
        }
    }
    None
}

fn at_line_start(raw: &str, index: usize) -> bool {
    index == 0 || raw.as_bytes().get(index.saturating_sub(1)) == Some(&b'\n')
}

fn line_end(raw: &str, index: usize) -> usize {
    raw[index..]
        .find('\n')
        .map_or(raw.len(), |offset| index + offset)
}

fn column_at(raw: &str, index: usize) -> usize {
    let prefix = &raw[..index];
    prefix
        .rsplit_once('\n')
        .map_or(prefix, |(_, last)| last)
        .chars()
        .count()
}
