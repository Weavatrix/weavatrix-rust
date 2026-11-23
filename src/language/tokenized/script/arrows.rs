//! Where a function-valued declaration ends.
//!
//! `const f = (...) => ...` and `const f = function (...) {...}` declare
//! functions, whatever their parameters look like: destructured objects and
//! defaults put braces inside the parameter list, and a type annotation can
//! put one in the return type, so the head is matched bracket by bracket
//! rather than stopped at the first brace. An arrow has no keyword that closes
//! it. A block body ends at its matching brace; an expression body ends where
//! its expression does - at a `;`, at the `,` or closing bracket of the
//! construct around it, at a `:` that closes an enclosing conditional, or at a
//! line break that semicolon insertion turns into a statement end.

use super::cursor::Cursor;

impl Cursor<'_> {
    /// The last token of the declaration initializer that follows the name at
    /// `name`, when that initializer is a function.
    pub(super) fn function_initializer(&self, name: usize) -> Option<usize> {
        let value = self.initializer_start(name)?;
        let mut head = value;
        if self.is(head, "async")
            && self.line(head + 1) == self.line(head)
            && (self.punct(head + 1, "(") || self.punct(head + 1, "<") || self.identifier(head + 1))
        {
            head += 1;
        }
        if self.is(head, "function") {
            return self.function_expression_end(head);
        }
        if self.punct(head, "<") {
            head = self.angle_end(head)? + 1;
        }
        if self.identifier(head) && self.arrow(head + 1) {
            return Some(self.arrow_end(head + 1));
        }
        if !self.punct(head, "(") {
            return None;
        }
        let mut after = self.partner(head)? + 1;
        if self.punct(after, ":") {
            after = self.return_type_arrow(after)?;
        }
        self.arrow(after).then(|| self.arrow_end(after))
    }

    /// The first token of the value assigned after an optional type
    /// annotation: `name: (a: A) => B = value`.
    fn initializer_start(&self, name: usize) -> Option<usize> {
        let assignment = |index: usize| {
            self.punct(index, "=") && !self.joined(index, "=") && !self.joined(index, ">")
        };
        if assignment(name + 1) {
            return Some(name + 2);
        }
        if !self.punct(name + 1, ":") {
            return None;
        }
        let limit = (name + 256).min(self.len());
        let mut cursor = name + 2;
        while cursor < limit {
            if !self.statement_continues(cursor - 1, cursor) {
                return None;
            }
            if self.bracket(cursor) > 0 {
                cursor = self.partner(cursor)? + 1;
                continue;
            }
            if self.punct(cursor, "<") {
                cursor = self.angle_end(cursor)? + 1;
                continue;
            }
            if self.arrow(cursor) {
                cursor += 2;
                continue;
            }
            if assignment(cursor) {
                return Some(cursor + 1);
            }
            if self.bracket(cursor) < 0 || self.punct(cursor, ";") || self.punct(cursor, ",") {
                return None;
            }
            cursor += 1;
        }
        None
    }

    /// The `=` of the `=>` that follows the return-type annotation opened by
    /// the `:` at `colon`: `(): Promise<{ id: string }> => ...`.
    fn return_type_arrow(&self, colon: usize) -> Option<usize> {
        let limit = (colon + 128).min(self.len());
        let mut cursor = colon + 1;
        while cursor < limit {
            if !self.statement_continues(cursor - 1, cursor) {
                return None;
            }
            if self.arrow(cursor) {
                return Some(cursor);
            }
            if self.bracket(cursor) > 0 {
                cursor = self.partner(cursor)? + 1;
                continue;
            }
            if self.punct(cursor, "<") {
                cursor = self.angle_end(cursor)? + 1;
                continue;
            }
            if self.bracket(cursor) < 0 || self.punct(cursor, ";") || self.punct(cursor, "=") {
                return None;
            }
            cursor += 1;
        }
        None
    }

    /// The closing brace of `function name<T>(...): R { ... }` starting at
    /// the `function` keyword.
    fn function_expression_end(&self, keyword: usize) -> Option<usize> {
        let mut cursor = keyword + 1;
        if self.punct(cursor, "*") {
            cursor += 1;
        }
        if self.identifier(cursor) {
            cursor += 1;
        }
        if self.punct(cursor, "<") {
            cursor = self.angle_end(cursor)? + 1;
        }
        if !self.punct(cursor, "(") {
            return None;
        }
        let body = self.body_after(self.partner(cursor)? + 1)?;
        self.partner(body)
    }

    /// The `{` that opens a function body at `start`, after an optional return
    /// type whose own braces are object types.
    pub(super) fn body_after(&self, start: usize) -> Option<usize> {
        if self.punct(start, "{") {
            return Some(start);
        }
        if !self.punct(start, ":") {
            return None;
        }
        let limit = (start + 128).min(self.len());
        let mut cursor = start + 1;
        while cursor < limit {
            if self.punct(cursor, "{") {
                let typed = ["|", "&", ":", ",", "<"]
                    .iter()
                    .any(|mark| self.punct(cursor - 1, mark));
                if !typed {
                    return Some(cursor);
                }
            }
            if self.bracket(cursor) > 0 {
                cursor = self.partner(cursor)? + 1;
                continue;
            }
            if self.bracket(cursor) < 0 || self.punct(cursor, ";") {
                return None;
            }
            cursor += 1;
        }
        None
    }

    /// The last token of the arrow whose `=>` starts at `operator`.
    fn arrow_end(&self, operator: usize) -> usize {
        let start = operator + 2;
        if start >= self.len() {
            return operator + 1;
        }
        if self.punct(start, "{") {
            return self.partner(start).unwrap_or(start);
        }
        self.expression_end(start)
    }

    /// The last token of the expression that starts at `start`.
    ///
    /// Bracketed groups are stepped over whole, so their commas and line
    /// breaks belong to them; templates and regular expressions are single
    /// tokens. A `?` opens a conditional whose `:` belongs to it, while `?.`
    /// and `??` open nothing.
    pub(super) fn expression_end(&self, start: usize) -> usize {
        let mut conditional = 0_u32;
        let mut last = start.saturating_sub(1);
        let mut cursor = start;
        while cursor < self.len() {
            if cursor > start && !self.statement_continues(cursor - 1, cursor) {
                break;
            }
            if self.bracket(cursor) < 0 || self.punct(cursor, ";") || self.punct(cursor, ",") {
                break;
            }
            if self.bracket(cursor) > 0 {
                // An unclosed bracket runs to the end of the file; the
                // expression cannot end inside it.
                last = self.partner(cursor).unwrap_or(self.len() - 1);
                cursor = last + 1;
                // `(b: number): number => a + b`: a return type is not the
                // `:` of a conditional.
                if conditional == 0
                    && self.punct(cursor, ":")
                    && let Some(operator) = self.return_type_arrow(cursor)
                {
                    last = operator + 1;
                    cursor = operator + 2;
                }
                continue;
            }
            if self.punct(cursor, "<")
                && let Some(end) = self.type_arguments_end(cursor)
            {
                last = end;
                cursor = end + 1;
                continue;
            }
            if self.punct(cursor, "?") && !self.joined(cursor, ".") {
                if self.joined(cursor, "?") {
                    last = cursor + 1;
                    cursor += 2;
                    continue;
                }
                conditional += 1;
            } else if self.punct(cursor, ":") {
                if conditional == 0 {
                    break;
                }
                conditional -= 1;
            }
            last = cursor;
            cursor += 1;
        }
        last
    }
}
