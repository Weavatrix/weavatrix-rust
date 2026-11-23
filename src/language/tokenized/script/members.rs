//! Declarations, in every form the parser records them.

use super::walk::{Found, Scope, State, Walker};
use weavatrix_parse::DeclarationKind;

/// What may precede a class member's name when no line break separates it
/// from the member before.
const MEMBER_PREFIXES: &[&str] = &[
    "{",
    "}",
    ",",
    ";",
    "public",
    "private",
    "protected",
    "static",
    "async",
    "get",
    "set",
    "readonly",
    "abstract",
    "declare",
];

impl Walker<'_, '_> {
    /// A keyword declaration or a class member starting at `index`.
    pub(super) fn declaration(&mut self, index: usize) -> Option<usize> {
        let cursor = self.cursor;
        let mut at = index;
        let mut exported = false;
        if cursor.is(at, "export") {
            exported = true;
            at += 1;
            if cursor.is(at, "default") {
                at += 1;
            }
        }
        for keyword in [
            "async", "declare", "abstract", "static", "public", "private",
        ] {
            if cursor.is(at, keyword) {
                at += 1;
            }
        }
        let kind = match cursor.text_at(at) {
            "function" => DeclarationKind::Function,
            "class" => DeclarationKind::Class,
            "interface" => DeclarationKind::Interface,
            "enum" => DeclarationKind::Enum,
            "type" => DeclarationKind::TypeAlias,
            "const" => DeclarationKind::Constant,
            "let" | "var" => DeclarationKind::Variable,
            _ => return self.class_member(at, exported),
        };
        if !cursor.identifier(at) {
            return None;
        }
        let name = if cursor.punct(at + 1, "*") {
            at + 2
        } else {
            at + 1
        };
        if !cursor.identifier(name) {
            return None;
        }
        let value_end = matches!(kind, DeclarationKind::Constant | DeclarationKind::Variable)
            .then(|| cursor.function_initializer(name))
            .flatten();
        let kind = if value_end.is_some() {
            DeclarationKind::Function
        } else {
            kind
        };
        let declaration = self.record(index, name, kind, exported, false);
        // `for (const item of items) use(item)` binds `item` for the loop
        // only; reading it as a module symbol made it dead code.
        self.found[declaration].loop_binding = at > 0
            && cursor.punct(at - 1, "(")
            && (cursor.is(at.wrapping_sub(2), "for")
                || (cursor.is(at.wrapping_sub(2), "await")
                    && cursor.is(at.wrapping_sub(3), "for")));
        let state = match value_end {
            Some(end) => {
                self.found[declaration].end = Some(end);
                State::Until(end)
            }
            None => State::Waiting,
        };
        match kind {
            DeclarationKind::Class | DeclarationKind::Interface | DeclarationKind::Enum => {
                self.open(declaration, state, true);
            }
            DeclarationKind::Function => self.open(declaration, state, false),
            _ => {}
        }
        Some(name + 1)
    }

    /// A method or field written directly inside a class or object body.
    fn class_member(&mut self, index: usize, exported: bool) -> Option<usize> {
        let cursor = self.cursor;
        let level = self.level;
        let inside = self.scopes.last().is_some_and(|scope| {
            scope.member_body
                && scope.state == State::Open(level.depth)
                && scope.home.paren == level.paren
                && scope.home.bracket == level.bracket
        });
        if !inside || !cursor.identifier(index) {
            return None;
        }
        // Decorators and semicolon-free fields end at a line break, which
        // starts the next member as surely as a `;` does.
        let starts_member = index == 0
            || MEMBER_PREFIXES.contains(&cursor.text_at(index - 1))
            || !cursor.statement_continues(index - 1, index);
        let name = cursor.text_at(index);
        if !starts_member || matches!(name, "return" | "if" | "for" | "while" | "switch") {
            return None;
        }
        let fields = self.scopes.last().is_some_and(|scope| scope.fields);
        if cursor.punct(index + 1, "(") || cursor.punct(index + 1, "<") {
            let declaration = self.record(index, index, DeclarationKind::Method, exported, true);
            self.open(declaration, State::Waiting, false);
            return Some(index + 1);
        }
        if !(cursor.punct(index + 1, ":") || cursor.punct(index + 1, "=")) || !fields {
            return None;
        }
        let declaration = self.record(index, index, DeclarationKind::Field, exported, true);
        // A field initializer is still written at class-body depth, so
        // stepping through it would read `new Map()` as another member.
        let next = self.skip_initializer(index + 1);
        let parsed = self.parser_skip(index + 1);
        self.found[declaration].unread = (parsed > next).then_some((next, parsed));
        Some(next)
    }

    fn record(
        &mut self,
        start: usize,
        name: usize,
        kind: DeclarationKind,
        exported: bool,
        member: bool,
    ) -> usize {
        self.found.push(Found {
            name: self.cursor.text_at(name).to_owned(),
            kind,
            start,
            name_token: name,
            end: None,
            owner: self.owner(),
            exported,
            member,
            unread: None,
            loop_binding: false,
        });
        self.found.len() - 1
    }

    fn open(&mut self, declaration: usize, state: State, members: bool) {
        let name = self.found[declaration].name.clone();
        let name = self.intern(&name);
        self.scopes.push(Scope {
            name,
            declaration: Some(declaration),
            state,
            member_body: members,
            fields: members,
            home: self.level,
            reports: true,
        });
    }

    /// The name an object literal opened at `open` is bound to, which owns
    /// the methods written inside it.
    pub(super) fn object_literal_owner(&self, open: usize) -> Option<String> {
        let cursor = self.cursor;
        let before = open.wrapping_sub(1);
        if cursor.is(before, "return") {
            return self.owner_name();
        }
        if (cursor.punct(before, "=") || cursor.punct(before, ":"))
            && cursor.identifier(open.wrapping_sub(2))
        {
            return Some(cursor.text_at(open - 2).to_owned());
        }
        // `Object.freeze({...})`: walk back through the current expression;
        // a `return` keeps the methods owned by the enclosing factory, while
        // an assignment gives the object its binding name.
        if cursor.punct(before, "(") {
            let boundary = open.saturating_sub(24);
            let mut scan = open - 1;
            while scan > boundary {
                scan -= 1;
                if cursor.is(scan, "return") {
                    return self.owner_name();
                }
                if cursor.punct(scan, "=") && cursor.identifier(scan.wrapping_sub(1)) {
                    return Some(cursor.text_at(scan - 1).to_owned());
                }
                if cursor.punct(scan, ";") || cursor.punct(scan, "{") || cursor.punct(scan, "}") {
                    break;
                }
            }
        }
        None
    }

    fn owner_name(&self) -> Option<String> {
        self.scopes
            .last()
            .and_then(|scope| self.names.get(scope.name as usize))
            .cloned()
    }

    /// Advances past a field initializer to the statement end that closes
    /// it: a `;`, the closing bracket around it, or a line break that ends
    /// the statement. Nested brackets are stepped over as a unit.
    fn skip_initializer(&self, start: usize) -> usize {
        let cursor = self.cursor;
        let limit = (start + 512).min(cursor.len());
        let mut scan = start;
        while scan < limit {
            if scan > start && !cursor.statement_continues(scan - 1, scan) {
                return scan;
            }
            if cursor.bracket(scan) > 0 {
                match cursor.partner(scan) {
                    Some(close) => {
                        scan = close + 1;
                        continue;
                    }
                    None => return start,
                }
            }
            if cursor.bracket(scan) < 0 {
                return scan;
            }
            if cursor.punct(scan, ";") {
                return scan + 1;
            }
            scan += 1;
        }
        start
    }

    /// Where the parser resumes after the same initializer. It knows no line
    /// breaks, so without a `;` it reads on to the end of the class body and
    /// never sees the members after the field.
    fn parser_skip(&self, start: usize) -> usize {
        let cursor = self.cursor;
        let limit = (start + 512).min(cursor.len());
        let mut nesting = 0_i32;
        for scan in start..limit {
            match cursor.bracket(scan) {
                1 => nesting += 1,
                -1 if nesting == 0 => return scan,
                -1 => nesting -= 1,
                _ if nesting == 0 && cursor.punct(scan, ";") => return scan + 1,
                _ => {}
            }
        }
        start
    }
}
