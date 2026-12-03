//! JavaScript and TypeScript structure, corrected where the parser's scope
//! stack goes wrong.
//!
//! weavatrix-parse 0.3.5 opens a scope for every function-like declaration
//! and waits for the `{` of its body. An expression-bodied arrow
//! (`const f = (x) => x + 1`), an interface method signature or an overload
//! never opens one, so the scope stays on the stack: it binds to whatever
//! brace comes next and owns every later declaration and call. Arrows whose
//! parameters are destructured (`({ id }) => ...`) are not recognised as
//! functions at all. The results were functions spanning their neighbours,
//! exported functions filtered out as somebody's locals, calls attributed to
//! the wrong caller, and methods read as calls.
//!
//! This pass walks the parser's own token stream once with a scope model that
//! drops a declaration's scope when its statement ends without a body and
//! gives a function-valued `const` exactly its parameters and body. It then
//! corrects the parser's kinds, extents and owners, restores the members it
//! lost, gives each passed name its own position, references a function
//! named as a value anywhere else, writes a receiver that is itself a member
//! as its whole chain, and ends every span after its last character so that
//! a column inside a name lies inside its span.

mod arrows;
mod asi;
mod calls;
mod cursor;
mod members;
mod modules;
mod reconcile;
pub(super) mod routes;
#[cfg(test)]
mod tests;
mod values;
mod walk;

use weavatrix_parse::{Facts, Language, Token};

/// Corrects one script file's parser facts in place. `tokens` is the file's
/// lite token stream.
pub(super) fn repair<'source>(
    facts: &mut Facts,
    text: &'source str,
    language: Language,
    tokens: &'source [Token],
) -> routes::RouteSyntax<'source> {
    let cursor = cursor::Cursor::new(text, tokens);
    let walk = walk::Walker::walk(&cursor);
    let lines = reconcile::Lines::new(text);
    let unread = reconcile::declarations(facts, &cursor, &walk, &lines);
    reconcile::reread(facts, text, language, &unread, &lines);
    reconcile::references(facts, &cursor, &walk);
    calls::split(facts, text, language, &lines);
    calls::qualify_receivers(facts, text);
    values::references(facts, &cursor, &walk, &lines);
    reconcile::close_spans(facts, &lines);
    routes::RouteSyntax::new(cursor, lines, facts)
}
