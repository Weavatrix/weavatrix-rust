//! The scope walk: which declaration owns each token.
//!
//! It reads the same forms as the parser - keyword declarations, class and
//! object-literal members, object literals named by their binding - but a
//! scope that waits for a body is dropped when its statement ends without
//! one, and a function-valued `const` owns exactly its parameters and body.

use super::cursor::Cursor;
use weavatrix_parse::DeclarationKind;

/// No enclosing declaration: the module itself.
pub(super) const MODULE: u32 = u32::MAX;

/// A declaration the walk found, located by token index.
pub(super) struct Found {
    pub(super) name: String,
    pub(super) kind: DeclarationKind,
    /// First token of the declaration, modifiers and keyword included.
    pub(super) start: usize,
    pub(super) name_token: usize,
    /// Last token of the body, when the declaration has one.
    pub(super) end: Option<usize>,
    pub(super) owner: u32,
    pub(super) exported: bool,
    /// A class or object member, which a confused parser reads as a call.
    pub(super) member: bool,
    /// Tokens after a field's initializer that the parser skipped with it.
    pub(super) unread: Option<(usize, usize)>,
    /// `for (const item of items)`: a binding of the loop, not a symbol.
    pub(super) loop_binding: bool,
}

/// Brace, parenthesis and bracket nesting at one token.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Level {
    pub(super) depth: i32,
    pub(super) paren: i32,
    pub(super) bracket: i32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum State {
    /// Declared; its body has not opened yet.
    Waiting,
    /// Inside the body that opened at this brace depth.
    Open(i32),
    /// A function-valued `const`, which owns every token up to this one.
    Until(usize),
}

pub(super) struct Scope {
    pub(super) name: u32,
    pub(super) declaration: Option<usize>,
    pub(super) state: State,
    /// Names written directly inside are class or object members.
    pub(super) member_body: bool,
    /// Classes declare fields; object literals only contribute methods.
    pub(super) fields: bool,
    pub(super) home: Level,
    /// Whether calls written inside are reported as this scope's. An object
    /// literal bound to a function's local is not a graph symbol, so its
    /// calls belong to the function.
    pub(super) reports: bool,
}

/// What the walk learned about one file.
pub(super) struct Walk {
    pub(super) names: Vec<String>,
    pub(super) found: Vec<Found>,
    /// Owner of each token, and the owner a type annotation in a member head
    /// reports: `constructor(private orders: Orders)` couples the class.
    pub(super) owners: Vec<(u32, u32)>,
}

pub(super) struct Walker<'cursor, 'source> {
    pub(super) cursor: &'cursor Cursor<'source>,
    pub(super) level: Level,
    pub(super) scopes: Vec<Scope>,
    pub(super) names: Vec<String>,
    pub(super) found: Vec<Found>,
}

impl<'cursor, 'source> Walker<'cursor, 'source> {
    pub(super) fn walk(cursor: &'cursor Cursor<'source>) -> Walk {
        let mut walker = Self {
            cursor,
            level: Level::default(),
            scopes: Vec::new(),
            names: Vec::new(),
            found: Vec::new(),
        };
        let mut owners = vec![(MODULE, MODULE); cursor.len()];
        let mut index = 0;
        while index < cursor.len() {
            walker.close_scopes(index);
            let owner = walker.reported_owner(|_| true);
            // Type annotations in a constructor's parameters couple the
            // class, which is what the parser reports for them.
            let head = walker.reported_owner(|scope| scope.state != State::Waiting);
            let next = walker.step(index).clamp(index + 1, cursor.len());
            for slot in &mut owners[index..next] {
                *slot = (owner, head);
            }
            index = next;
        }
        Walk {
            names: walker.names,
            found: walker.found,
            owners,
        }
    }

    pub(super) fn owner(&self) -> u32 {
        self.scopes.last().map_or(MODULE, |scope| scope.name)
    }

    /// The innermost scope that reports the calls written in it, among those
    /// `eligible`.
    fn reported_owner(&self, eligible: impl Fn(&Scope) -> bool) -> u32 {
        self.scopes
            .iter()
            .rev()
            .find(|scope| scope.reports && eligible(scope))
            .map_or(MODULE, |scope| scope.name)
    }

    /// Whether a function or method encloses the current token.
    fn inside_function(&self) -> bool {
        self.scopes.iter().any(|scope| {
            scope.declaration.is_some_and(|declaration| {
                matches!(
                    self.found[declaration].kind,
                    DeclarationKind::Function | DeclarationKind::Method
                )
            })
        })
    }

    pub(super) fn intern(&mut self, name: &str) -> u32 {
        self.names.push(name.to_owned());
        u32::try_from(self.names.len() - 1).unwrap_or(MODULE)
    }

    /// Pops every scope whose body closed, whose range ended, or whose
    /// statement ended before a body opened.
    fn close_scopes(&mut self, index: usize) {
        while let Some(top) = self.scopes.last() {
            let ended = match top.state {
                State::Open(depth) => self.level.depth < depth,
                State::Until(end) => index > end || self.level.depth < top.home.depth,
                State::Waiting => self.abandoned(top.home, index),
            };
            if !ended {
                break;
            }
            self.scopes.pop();
        }
    }

    /// Whether a declaration still waiting for its body at `home` never gets
    /// one: its block closed, its statement ended with `;`, or a line break
    /// ended it - an interface method signature or an overload.
    fn abandoned(&self, home: Level, index: usize) -> bool {
        let level = self.level;
        if level.depth < home.depth || level.paren < home.paren || level.bracket < home.bracket {
            return true;
        }
        if level != home {
            return false;
        }
        let cursor = self.cursor;
        cursor.punct(index, ";")
            || (index > 0
                && cursor.line(index) > cursor.last_line(index - 1)
                && !cursor.punct(index, "{")
                && !cursor.statement_continues(index - 1, index))
    }

    fn step(&mut self, index: usize) -> usize {
        let cursor = self.cursor;
        if cursor.punct(index, "{") {
            self.open_brace(index);
            return index + 1;
        }
        if cursor.punct(index, "}") {
            self.close_brace(index);
            return index + 1;
        }
        match cursor.bracket(index) {
            0 => {}
            step if cursor.punct(index, "(") || cursor.punct(index, ")") => {
                self.level.paren += step;
                return index + 1;
            }
            step => {
                self.level.bracket += step;
                return index + 1;
            }
        }
        if (cursor.is(index, "import") || cursor.is(index, "export"))
            && let Some(next) = self.module_statement(index)
        {
            return next;
        }
        if cursor.kind(index) == Some(weavatrix_parse::TokenKind::String)
            && let Some(next) = self.route_table(index)
        {
            return next;
        }
        if cursor.identifier(index)
            && let Some(next) = self.declaration(index)
        {
            return next;
        }
        index + 1
    }

    fn open_brace(&mut self, index: usize) {
        let object_owner = self.object_literal_owner(index);
        let waiting = self
            .scopes
            .last()
            .is_some_and(|scope| scope.state == State::Waiting);
        // `function f(): { id: string } {` - the first brace is the return
        // type, not the body.
        let type_literal = index > 0 && self.cursor.punct(index - 1, ":");
        self.level.depth += 1;
        let level = self.level;
        if let Some(top) = self.scopes.last_mut()
            && top.state == State::Waiting
            && top.home.paren == level.paren
            && top.home.bracket == level.bracket
            && !type_literal
        {
            top.state = State::Open(level.depth);
        } else if !waiting && let Some(name) = object_owner {
            let name = self.intern(&name);
            let reports = !self.inside_function();
            self.scopes.push(Scope {
                name,
                declaration: None,
                state: State::Open(level.depth),
                member_body: true,
                fields: false,
                home: level,
                reports,
            });
        }
    }

    fn close_brace(&mut self, index: usize) {
        let depth = self.level.depth;
        if let Some(declaration) = self
            .scopes
            .iter()
            .rev()
            .find(|scope| scope.state == State::Open(depth))
            .and_then(|scope| scope.declaration)
            && let Some(found) = self.found.get_mut(declaration)
        {
            found.end = Some(index);
        }
        self.level.depth -= 1;
    }
}
