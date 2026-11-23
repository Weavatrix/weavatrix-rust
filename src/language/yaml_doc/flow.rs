//! Flow collections: `[Read, Grep]`, `{name: x, tags: [a, b]}`. Items are
//! quoted or plain scalars and nested flow collections; tags, anchors, and
//! complex keys stay a diagnostic that names the file and line.

use super::scan::Parser;
use super::value::{Node, Scalar};
use crate::model::Diagnostic;

impl Parser<'_> {
    pub(super) fn parse_flow(&mut self, depth: usize) -> Result<Node, Diagnostic> {
        let node = self.flow_node(depth)?;
        let rest = self.raw[self.pos..].split('\n').next().unwrap_or("").trim();
        if !rest.is_empty() && !rest.starts_with('#') {
            return Err(self.error("unexpected text after a flow collection"));
        }
        Ok(node)
    }

    fn flow_node(&mut self, depth: usize) -> Result<Node, Diagnostic> {
        self.budget(depth)?;
        self.skip_flow_space();
        match self.peek() {
            Some('[') => self.flow_sequence(depth),
            Some('{') => self.flow_mapping(depth),
            Some('\'' | '"') => Ok(Node::Scalar(self.parse_quoted()?)),
            Some('&' | '*' | '!') => Err(self.error("YAML tags and aliases are not executed")),
            Some(_) => Ok(Node::Scalar(self.flow_plain())),
            None => Err(self.error("unterminated flow collection")),
        }
    }

    fn flow_sequence(&mut self, depth: usize) -> Result<Node, Diagnostic> {
        let start = self.pos;
        self.pos += 1;
        let mut items = Vec::new();
        loop {
            self.skip_flow_space();
            match self.peek() {
                Some(']') => {
                    self.pos += 1;
                    break;
                }
                None => return Err(self.error("unterminated flow sequence")),
                _ => {}
            }
            items.push(self.flow_node(depth + 1)?);
            self.flow_separator(']', "flow sequence")?;
        }
        Ok(Node::Sequence {
            items,
            start,
            end: self.pos,
        })
    }

    fn flow_mapping(&mut self, depth: usize) -> Result<Node, Diagnostic> {
        let start = self.pos;
        self.pos += 1;
        let mut entries: Vec<(Scalar, Node)> = Vec::new();
        loop {
            self.skip_flow_space();
            let key = match self.peek() {
                Some('}') => {
                    self.pos += 1;
                    break;
                }
                None => return Err(self.error("unterminated flow mapping")),
                Some('[' | '{') => {
                    return Err(self.error("complex flow mapping keys are not admitted"));
                }
                Some('\'' | '"') => self.parse_quoted()?,
                Some(_) => self.flow_plain(),
            };
            if entries
                .iter()
                .any(|(existing, _)| existing.decoded == key.decoded)
            {
                return Err(self.error(format!("duplicate YAML key {}", key.decoded)));
            }
            self.skip_flow_space();
            let value = if self.consume(':') {
                self.skip_flow_space();
                if matches!(self.peek(), Some(',' | '}')) {
                    self.empty_scalar()
                } else {
                    self.flow_node(depth + 1)?
                }
            } else {
                self.empty_scalar()
            };
            entries.push((key, value));
            self.flow_separator('}', "flow mapping")?;
        }
        Ok(Node::Mapping {
            entries,
            start,
            end: self.pos,
        })
    }

    fn flow_separator(&mut self, close: char, what: &str) -> Result<(), Diagnostic> {
        self.skip_flow_space();
        match self.peek() {
            Some(',') => {
                self.pos += 1;
                Ok(())
            }
            Some(found) if found == close => Ok(()),
            _ => Err(self.error(format!("expected ',' or '{close}' in a {what}"))),
        }
    }

    /// A plain scalar in flow context ends at a flow indicator, a line break,
    /// a ` #` comment, or a `:` followed by a space or an indicator.
    fn flow_plain(&mut self) -> Scalar {
        let start = self.pos;
        while let Some(character) = self.peek() {
            if matches!(character, ',' | '[' | ']' | '{' | '}' | '\n') {
                break;
            }
            if character == '#' && self.raw[..self.pos].ends_with([' ', '\t']) {
                break;
            }
            if character == ':'
                && self.raw[self.pos + 1..]
                    .chars()
                    .next()
                    .is_none_or(|next| next.is_whitespace() || matches!(next, ',' | ']' | '}'))
            {
                break;
            }
            self.pos += character.len_utf8();
        }
        let raw = self.raw[start..self.pos].trim_end();
        Scalar {
            decoded: raw.to_owned(),
            raw_start: start,
            raw_end: start + raw.len(),
        }
    }

    fn skip_flow_space(&mut self) {
        loop {
            match self.peek() {
                Some(' ' | '\t' | '\n' | '\r') => self.pos += 1,
                Some('#') => self.skip_to_eol(),
                _ => return,
            }
        }
    }
}
