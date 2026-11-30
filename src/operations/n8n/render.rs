//! One JSON object re-written for display: a long string keeps its head and
//! says how much it left out, a secret value is replaced, and everything else
//! (keys, structure, short values, line breaks) is copied as written.

use super::extent::{past_container, past_string};

/// Strings longer than this many characters are shortened.
const STRING_CAP: usize = 160;
/// Characters a shortened string keeps.
const STRING_HEAD: usize = 100;
/// Containers nested deeper than this are not rendered.
const MAX_DEPTH: usize = 48;
/// Parameters that hold a node's code.
pub(super) const CODE_KEYS: &[&str] = &["jsCode", "pythonCode", "functionCode", "functionItemCode"];

/// A string the rendering shortened.
pub(super) struct Shortened {
    /// Lines below the first line of the object.
    pub line: u32,
    pub key: String,
    pub chars: usize,
}

pub(super) struct Rendered {
    pub text: String,
    /// Offsets in `text` that end a whole token: the places a line may be cut.
    pub cuts: Vec<usize>,
    pub shortened: Vec<Shortened>,
    /// Lines below the first line of the object where a code parameter starts.
    pub code_line: Option<u32>,
}

/// Renders the object in `text`. With `collapse`, the containers directly
/// inside it are shown as `{...}` or `[...]`.
pub(super) fn render(text: &str, collapse: bool) -> Option<Rendered> {
    let mut walk = Walk {
        text,
        at: 0,
        out: String::new(),
        cuts: Vec::new(),
        shortened: Vec::new(),
        lines: 0,
        keys: Vec::new(),
        collapse,
        code_line: None,
    };
    walk.value(0)?;
    Some(Rendered {
        text: walk.out,
        cuts: walk.cuts,
        shortened: walk.shortened,
        code_line: walk.code_line,
    })
}

struct Walk<'a> {
    text: &'a str,
    at: usize,
    out: String,
    cuts: Vec<usize>,
    shortened: Vec<Shortened>,
    lines: u32,
    keys: Vec<String>,
    collapse: bool,
    code_line: Option<u32>,
}

impl<'a> Walk<'a> {
    fn byte(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn blanks(&mut self) {
        while let Some(byte) = self.byte().filter(u8::is_ascii_whitespace) {
            self.lines += u32::from(byte == b'\n');
            self.out.push(char::from(byte));
            self.at += 1;
        }
    }

    fn token(&mut self, text: &str) {
        self.out.push_str(text);
        self.cuts.push(self.out.len());
    }

    fn value(&mut self, depth: usize) -> Option<()> {
        self.blanks();
        match self.byte()? {
            b'{' | b'[' if depth > MAX_DEPTH => None,
            b'{' | b'[' if self.collapse && depth == 1 => self.collapsed(),
            b'{' => self.object(depth),
            b'[' => self.array(depth),
            b'"' => self.string(false),
            _ => self.literal(),
        }
    }

    fn collapsed(&mut self) -> Option<()> {
        let open = self.byte()?;
        let end = past_container(self.text.as_bytes(), self.at)?;
        self.lines += u32::try_from(self.text[self.at..end].matches('\n').count()).unwrap_or(0);
        self.at = end;
        self.token(if open == b'{' { "{...}" } else { "[...]" });
        Some(())
    }

    fn object(&mut self, depth: usize) -> Option<()> {
        self.at += 1;
        self.token("{");
        loop {
            self.blanks();
            match self.byte()? {
                b'}' => break,
                b',' => {
                    self.at += 1;
                    self.token(",");
                }
                b'"' => {
                    let key = self.key()?;
                    self.blanks();
                    (self.byte()? == b':').then_some(())?;
                    self.at += 1;
                    self.token(":");
                    self.keys.push(key);
                    self.value(depth + 1)?;
                    self.keys.pop();
                }
                _ => return None,
            }
        }
        self.at += 1;
        self.token("}");
        Some(())
    }

    fn array(&mut self, depth: usize) -> Option<()> {
        self.at += 1;
        self.token("[");
        let mut index = 0_usize;
        loop {
            self.blanks();
            match self.byte()? {
                b']' => break,
                b',' => {
                    self.at += 1;
                    self.token(",");
                    index += 1;
                }
                _ => {
                    self.keys.push(index.to_string());
                    self.value(depth + 1)?;
                    self.keys.pop();
                }
            }
        }
        self.at += 1;
        self.token("]");
        Some(())
    }

    fn key(&mut self) -> Option<String> {
        let key = self.inner(self.at)?.to_owned();
        self.string(true)?;
        Some(key)
    }

    fn at_code_parameter(&self) -> bool {
        matches!(self.keys.as_slice(), [first, key]
            if first == "parameters" && CODE_KEYS.contains(&key.as_str()))
    }

    /// The characters between the quotes of the string opening at `start`.
    fn inner(&self, start: usize) -> Option<&'a str> {
        let end = past_string(self.text.as_bytes(), start);
        self.text.get(start + 1..end.checked_sub(1)?)
    }

    fn string(&mut self, is_key: bool) -> Option<()> {
        let start = self.at;
        let end = past_string(self.text.as_bytes(), start);
        let inner = self.inner(start)?;
        self.at = end;
        if !is_key && self.secret(inner) {
            self.token("\"[redacted]\"");
            return Some(());
        }
        if !is_key && self.at_code_parameter() {
            self.code_line.get_or_insert(self.lines);
        }
        let chars = inner.chars().count();
        if chars <= STRING_CAP {
            self.token(&self.text[start..end]);
            return Some(());
        }
        let kept = safe_head(inner, STRING_HEAD);
        let left = chars - kept.chars().count();
        self.shortened.push(Shortened {
            line: self.lines,
            key: self.keys.last().cloned().unwrap_or_default(),
            chars: left,
        });
        self.token(&format!("\"{kept}...[+{left} chars]\""));
        Some(())
    }

    fn literal(&mut self) -> Option<()> {
        let start = self.at;
        while self
            .byte()
            .is_some_and(|byte| !byte.is_ascii_whitespace() && !matches!(byte, b',' | b'}' | b']'))
        {
            self.at += 1;
        }
        (self.at > start).then_some(())?;
        let literal = &self.text[start..self.at];
        let shown = if self.secret("") {
            "\"[redacted]\""
        } else {
            literal
        };
        self.token(shown);
        Some(())
    }

    fn secret(&self, text: &str) -> bool {
        let pointer = self.keys.iter().fold(String::new(), |mut path, key| {
            path.push('/');
            path.push_str(key);
            path
        });
        crate::language::n8n_looks_secret(&pointer, text)
    }
}

/// The longest prefix of at most `max` characters that does not end inside
/// an escape sequence.
fn safe_head(inner: &str, max: usize) -> &str {
    let bytes = inner.as_bytes();
    let mut at = 0;
    let mut chars = 0;
    while at < bytes.len() && chars < max {
        let width = match bytes[at] {
            b'\\' if bytes.get(at + 1) == Some(&b'u') => 6,
            b'\\' => 2,
            byte if byte < 0x80 => 1,
            byte if byte >= 0xF0 => 4,
            byte if byte >= 0xE0 => 3,
            _ => 2,
        };
        if !inner.is_char_boundary((at + width).min(inner.len())) {
            break;
        }
        at = (at + width).min(inner.len());
        chars += 1;
    }
    &inner[..at]
}

#[cfg(test)]
mod tests {
    use super::{render, safe_head};

    #[test]
    fn a_long_string_keeps_its_head_and_the_keys_after_it() {
        let long = "x".repeat(500);
        let text =
            format!("{{\n  \"parameters\": {{\"jsCode\": \"{long}\"}},\n  \"name\": \"A\"\n}}");
        let rendered = render(&text, false).unwrap();
        assert!(
            rendered.text.contains("\"name\": \"A\""),
            "{}",
            rendered.text
        );
        assert!(rendered.text.contains("[+400 chars]"), "{}", rendered.text);
        assert_eq!(rendered.shortened[0].key, "jsCode");
        assert_eq!(rendered.code_line, Some(1));
    }

    #[test]
    fn a_head_never_ends_inside_an_escape() {
        assert_eq!(safe_head("ab\\u00e9cd", 3), "ab\\u00e9");
        assert_eq!(safe_head("ab\\\"cd", 3), "ab\\\"");
        assert_eq!(safe_head("héllo", 2), "hé");
    }
}
