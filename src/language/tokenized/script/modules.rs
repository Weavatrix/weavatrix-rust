//! Statements the parser reads as a unit, so their tokens never declare
//! anything: import and re-export clauses, and route tables.

use super::walk::Walker;
use weavatrix_parse::TokenKind;

impl Walker<'_, '_> {
    /// The token after an `import ... from 'x'`, `import 'x'`, `import('x')`
    /// or `export ... from 'x'` / `export { local }` statement.
    pub(super) fn module_statement(&self, index: usize) -> Option<usize> {
        let cursor = self.cursor;
        let exporting = cursor.is(index, "export");
        let mut at = index + 1;
        if cursor.is(at, "type") {
            at += 1;
        }
        if exporting && !self.clause_reaches_from(at) {
            return self.local_reexport_end(at);
        }
        if !exporting && cursor.punct(at, "(") {
            return (cursor.kind(at + 1) == Some(TokenKind::String)).then_some(at + 2);
        }
        let limit = (index + 512).min(cursor.len());
        let mut scan = at;
        while scan < limit {
            if cursor.kind(scan) == Some(TokenKind::String) {
                return Some(scan + 1);
            }
            // Between the keyword and the specifier an import clause holds
            // only names and the punctuation that groups them.
            if cursor.kind(scan) == Some(TokenKind::Punctuation)
                && !matches!(cursor.text_at(scan), "{" | "}" | "," | "*")
            {
                return None;
            }
            scan += 1;
        }
        None
    }

    /// Whether an `export` clause is a re-export: only names, braces, commas
    /// and `*` stand between `export` and its `from`. `export default
    /// function f() { Array.from(x) }` declares `f`; it forwards nothing.
    fn clause_reaches_from(&self, start: usize) -> bool {
        let cursor = self.cursor;
        let limit = (start + 512).min(cursor.len());
        let mut scan = start;
        while scan < limit {
            if cursor.is(scan, "from") {
                return true;
            }
            let clause = cursor.identifier(scan)
                || matches!(cursor.text_at(scan), "{" | "}" | "," | "*")
                    && cursor.kind(scan) == Some(TokenKind::Punctuation);
            if !clause {
                return false;
            }
            scan += 1;
        }
        false
    }

    /// The token after `export { a, b as c }`.
    fn local_reexport_end(&self, open: usize) -> Option<usize> {
        let cursor = self.cursor;
        if !cursor.punct(open, "{") {
            return None;
        }
        let limit = (open + 512).min(cursor.len());
        (open + 1..limit)
            .find(|scan| cursor.punct(*scan, "}"))
            .map(|close| close + 1)
    }

    /// A route table written as an object, `{ '/items': { POST: handler } }`,
    /// which the parser reads whole.
    pub(super) fn route_table(&self, index: usize) -> Option<usize> {
        let cursor = self.cursor;
        let path = cursor.text_at(index).trim_start_matches(['"', '\'', '`']);
        if !path.starts_with('/') || !cursor.punct(index + 1, ":") || !cursor.punct(index + 2, "{")
        {
            return None;
        }
        let limit = (index + 128).min(cursor.len());
        let mut scan = index + 3;
        let mut depth = 1_i32;
        while scan < limit && depth > 0 {
            if cursor.punct(scan, "{") {
                depth += 1;
            } else if cursor.punct(scan, "}") {
                depth -= 1;
            }
            scan += 1;
        }
        Some(scan)
    }
}
