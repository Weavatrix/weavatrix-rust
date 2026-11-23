//! Where a line break ends a statement written without a semicolon.
//!
//! Automatic semicolon insertion ends a statement at a line break only when
//! the line could stop there and the next line could not continue it. Arrow
//! bodies, field initializers and member heads ask these questions token by
//! token, so a file written without semicolons gets the same boundaries as one
//! written with them.

use super::cursor::Cursor;
use weavatrix_parse::TokenKind;

/// Words that need an operand after them, so a line cannot end on one.
const OPERAND_WORDS: &[&str] = &[
    "as",
    "await",
    "delete",
    "extends",
    "implements",
    "in",
    "instanceof",
    "keyof",
    "new",
    "of",
    "satisfies",
    "typeof",
    "void",
    "yield",
];

/// Words that carry the previous line on: operators spelled as words, and the
/// heritage clauses of a class head written across lines.
const CONTINUING_WORDS: &[&str] = &[
    "as",
    "extends",
    "implements",
    "in",
    "instanceof",
    "satisfies",
];

impl Cursor<'_> {
    /// Whether a statement still running at `previous` carries on at `next`.
    pub(super) fn statement_continues(&self, previous: usize, next: usize) -> bool {
        if next >= self.len() {
            return false;
        }
        if self.line(next) <= self.last_line(previous) {
            return true;
        }
        !self.ends_expression(previous) || self.continues_expression(next)
    }

    /// Whether an expression can stop after the token at `index`.
    pub(super) fn ends_expression(&self, index: usize) -> bool {
        match self.kind(index) {
            Some(TokenKind::Identifier) => !OPERAND_WORDS.contains(&self.text_at(index)),
            Some(TokenKind::Punctuation) => match self.text_at(index) {
                ")" | "]" | "}" => true,
                // `count++` ends a line; a binary `+` does not.
                mark @ ("+" | "-") => {
                    index > 1
                        && self.punct(index - 1, mark)
                        && self.joined(index - 1, mark)
                        && (self.identifier(index - 2)
                            || self.punct(index - 2, ")")
                            || self.punct(index - 2, "]"))
                }
                ">" => self.closes_element(index) || self.closes_type_arguments(index),
                // TypeScript's non-null assertion `value!` is postfix.
                "!" => {
                    index > 0
                        && self.joined(index - 1, "!")
                        && (self.identifier(index - 1)
                            || self.punct(index - 1, ")")
                            || self.punct(index - 1, "]"))
                }
                _ => false,
            },
            Some(_) => true,
            None => false,
        }
    }

    /// Whether the token at `index`, first on its line, continues the
    /// expression on the line before.
    fn continues_expression(&self, index: usize) -> bool {
        match self.kind(index) {
            Some(TokenKind::Punctuation) => match self.text_at(index) {
                // `++x` at the start of a line begins a new statement.
                mark @ ("+" | "-") => !self.joined(index, mark),
                "!" => self.joined(index, "="),
                "." | "?" | "(" | "[" | "*" | "/" | "%" | "=" | "<" | ">" | "&" | "|" | "^"
                | "," | ":" => true,
                _ => false,
            },
            Some(TokenKind::Identifier) => CONTINUING_WORDS.contains(&self.text_at(index)),
            Some(TokenKind::String) => self.text_at(index).starts_with('`'),
            _ => false,
        }
    }

    /// Whether the `>` at `index` ends a JSX element: `<br />`, `</li>`, `</>`.
    fn closes_element(&self, index: usize) -> bool {
        if index > 0 && self.punct(index - 1, "/") && self.joined(index - 1, ">") {
            return true;
        }
        let boundary = index.saturating_sub(16);
        let mut cursor = index;
        while cursor > boundary {
            cursor -= 1;
            if self.punct(cursor, "/") {
                return cursor > 0 && self.punct(cursor - 1, "<") && self.joined(cursor - 1, "/");
            }
            let name_part = self.identifier(cursor)
                || self.punct(cursor, ".")
                || self.punct(cursor, "-")
                || self.punct(cursor, ":");
            if !name_part {
                return false;
            }
        }
        false
    }

    /// Whether the `>` at `index` closes type arguments written against a
    /// name, as in `x as Record<string, number>`, rather than comparing.
    fn closes_type_arguments(&self, index: usize) -> bool {
        if self.arrow(index.wrapping_sub(1)) {
            return false;
        }
        let boundary = index.saturating_sub(64);
        let mut angles = 0_i32;
        let mut cursor = index + 1;
        while cursor > boundary {
            cursor -= 1;
            if self.bracket(cursor) < 0 {
                match self.partner(cursor) {
                    Some(open) => {
                        cursor = open;
                        continue;
                    }
                    None => return false,
                }
            }
            if self.bracket(cursor) > 0 || self.punct(cursor, ";") {
                return false;
            }
            if self.punct(cursor, ">") && !self.arrow(cursor.wrapping_sub(1)) {
                angles += 1;
            } else if self.punct(cursor, "<") {
                angles -= 1;
                if angles == 0 {
                    return cursor > 0
                        && self.identifier(cursor - 1)
                        && self.joined(cursor - 1, "<");
                }
            }
        }
        false
    }

    /// The `>` that closes type arguments written against a name at the `<`
    /// at `open` - `new Map<string, number>()` - so that their commas do not
    /// end the expression around them.
    pub(super) fn type_arguments_end(&self, open: usize) -> Option<usize> {
        if open == 0 || !self.identifier(open - 1) || !self.joined(open - 1, "<") {
            return None;
        }
        let end = self.angle_end(open)?;
        (open + 1..=end)
            .all(|cursor| self.statement_continues(cursor - 1, cursor))
            .then_some(end)
    }
}
