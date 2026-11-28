//! Functions and classes named as values.
//!
//! The parser references a name only where it is called or passed to a call,
//! so `handler = onClick`, `{ run: start, stop }`, `[first, second]`,
//! `export { later }` and `export default App` left the function they name
//! without a single incoming edge, and dead-code review reported it. Every
//! other occurrence of a function or class this file declares is read here
//! as a use, owned the way a passed name is.

use super::cursor::Cursor;
use super::reconcile::Lines;
use super::walk::{MODULE, Walk};
use std::collections::BTreeSet;
use weavatrix_parse::{DeclarationKind, Facts, Reference, ReferenceKind};

/// Words after which a name is declared or renamed rather than used.
const BINDING_WORDS: &[&str] = &[
    "function",
    "class",
    "let",
    "const",
    "var",
    "as",
    "import",
    "interface",
    "type",
    "enum",
    "get",
    "set",
    "static",
];

/// Adds a `Uses` reference for every value occurrence of a function or class
/// declared in this file that no call or passed name already covers.
pub(super) fn references(facts: &mut Facts, cursor: &Cursor<'_>, walk: &Walk, lines: &Lines<'_>) {
    let named = facts
        .declarations
        .iter()
        .filter(|declaration| {
            matches!(
                declaration.kind,
                DeclarationKind::Function | DeclarationKind::Class
            )
        })
        .map(|declaration| declaration.name.clone())
        .collect::<BTreeSet<_>>();
    if named.is_empty() {
        return;
    }
    let declared = walk
        .found
        .iter()
        .map(|found| found.name_token)
        .collect::<BTreeSet<_>>();
    let placed = facts
        .references
        .iter()
        .map(|reference| reference.span.start)
        .collect::<BTreeSet<_>>();
    let mut found = Vec::new();
    let mut next = 0;
    while next < cursor.len() {
        if let Some(end) = foreign_clause_end(cursor, next) {
            next = end.max(next + 1);
            continue;
        }
        let index = next;
        next += 1;
        let token = &cursor.tokens[index];
        if !cursor.identifier(index)
            || declared.contains(&index)
            || placed.contains(&token.start)
            || !named.contains(cursor.text_at(index))
            || !value_position(cursor, index)
        {
            continue;
        }
        let (_, head) = walk.owners[index];
        found.push(Reference {
            name: cursor.text_at(index).to_owned(),
            kind: ReferenceKind::Uses,
            receiver: None,
            span: lines.span(token.start, token.end),
            owner: (head != MODULE).then(|| walk.names[head as usize].clone()),
            string_arguments: Vec::new(),
            name_arguments: Vec::new(),
        });
    }
    facts.references.extend(found);
}

/// The token after an `import ... 'x'` or `export { .. } from 'x'` clause,
/// whose names belong to the other module.
fn foreign_clause_end(cursor: &Cursor<'_>, index: usize) -> Option<usize> {
    let after_string = |from: usize| {
        (from..cursor.len().min(from + 512))
            .find(|scan| cursor.kind(*scan) == Some(weavatrix_parse::TokenKind::String))
            .map(|scan| scan + 1)
    };
    if cursor.is(index, "import") && !cursor.punct(index + 1, "(") {
        return after_string(index + 1);
    }
    if cursor.is(index, "export") && cursor.punct(index + 1, "{") {
        let close = cursor.partner(index + 1)?;
        return cursor
            .is(close + 1, "from")
            .then(|| after_string(close + 2))?;
    }
    None
}

/// Whether the name at `index` is read as a value: not a member (`a.name`),
/// not called (`name(`), not an object key (`{ name: 1 }`), not assigned or
/// an arrow parameter (`name = ..`, `name => ..`), and not bound by a
/// declaration keyword or an `as` rename.
fn value_position(cursor: &Cursor<'_>, index: usize) -> bool {
    if index > 0 {
        let before = cursor.text_at(index - 1);
        if cursor.kind(index - 1) == Some(weavatrix_parse::TokenKind::Punctuation)
            && before.ends_with('.')
        {
            return false;
        }
        if cursor.identifier(index - 1) && BINDING_WORDS.contains(&before) {
            return false;
        }
    }
    if cursor.punct(index + 1, "(") {
        return false;
    }
    if cursor.punct(index + 1, "=") && !cursor.joined(index + 1, "=") {
        return false;
    }
    let key_slot = index > 0 && (cursor.punct(index - 1, "{") || cursor.punct(index - 1, ","));
    !(key_slot && cursor.punct(index + 1, ":"))
}
