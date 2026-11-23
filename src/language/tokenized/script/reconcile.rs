//! Writes what the scope walk learned back onto the parser's facts.

use super::cursor::Cursor;
use super::walk::{MODULE, Walk};
use std::collections::BTreeMap;
use weavatrix_parse::{Declaration, DeclarationKind, Facts, Language, ReferenceKind, Span};

/// Line starts of one source, for positions computed from byte offsets.
pub(super) struct Lines<'source> {
    text: &'source str,
    starts: Vec<usize>,
}

impl<'source> Lines<'source> {
    pub(super) fn new(text: &'source str) -> Self {
        let starts = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(index, _)| index + 1))
            .collect();
        Self { text, starts }
    }

    /// One-based line and character column of byte `offset`.
    pub(super) fn position(&self, offset: usize) -> (u32, u32) {
        let row = self
            .starts
            .partition_point(|start| *start <= offset)
            .saturating_sub(1);
        let start = self.starts.get(row).copied().unwrap_or(0);
        let column = self
            .text
            .get(start..offset)
            .map_or(0, |prefix| prefix.chars().count());
        (
            u32::try_from(row + 1).unwrap_or(u32::MAX),
            u32::try_from(column + 1).unwrap_or(u32::MAX),
        )
    }

    /// A span over bytes `start..end`, ending after its last character.
    pub(super) fn span(&self, start: usize, end: usize) -> Span {
        let (line, column) = self.position(start);
        let (end_line, end_column) = self.position(end);
        Span {
            start,
            end,
            line,
            column,
            end_line,
            end_column,
        }
    }

    /// Moves the end of `span` to just after its last character, the
    /// convention every other adapter's identifier spans follow, so a column
    /// anywhere inside a name lies inside its span.
    fn close(&self, span: &mut Span) {
        (span.end_line, span.end_column) = self.position(span.end);
    }
}

/// Corrects kinds, extents and owners, and restores declarations the parser
/// lost to a scope that never closed. Returns the byte ranges the parser
/// skipped together with a field initializer, whose calls it never read.
pub(super) fn declarations(
    facts: &mut Facts,
    cursor: &Cursor<'_>,
    walk: &Walk,
    lines: &Lines<'_>,
) -> Vec<(usize, usize)> {
    let owner = |id: u32| (id != MODULE).then(|| walk.names[id as usize].clone());
    let extent = |span: Span, end: Option<usize>| {
        end.and_then(|end| cursor.tokens.get(end))
            .map_or(span, |last| lines.span(span.start, last.end.max(span.end)))
    };
    let by_name_end = walk
        .found
        .iter()
        .enumerate()
        .map(|(slot, found)| (cursor.tokens[found.name_token].end, slot))
        .collect::<BTreeMap<_, _>>();
    let mut matched = vec![false; walk.found.len()];
    let template = facts.declarations.first().cloned();
    facts.declarations.retain_mut(|declaration| {
        let Some(&slot) = by_name_end.get(&declaration.span.end) else {
            return true;
        };
        let found = &walk.found[slot];
        if found.name != declaration.name {
            return true;
        }
        matched[slot] = true;
        declaration.kind = found.kind;
        declaration.owner = owner(found.owner);
        declaration.extent = extent(declaration.span, found.end);
        !found.loop_binding
    });
    let unread = walk
        .found
        .iter()
        .zip(&matched)
        .filter_map(|(found, seen)| found.unread.filter(|_| *seen))
        .map(|(from, to)| (cursor.tokens[from].start, cursor.tokens[to - 1].end))
        .collect();
    let Some(template) = template else {
        return unread;
    };
    let lost = walk
        .found
        .iter()
        .zip(&matched)
        .filter(|(found, seen)| !**seen && !found.loop_binding);
    for (found, _) in lost {
        let start = cursor.tokens[found.start].start;
        let span = lines.span(start, cursor.tokens[found.name_token].end);
        facts.declarations.push(rebuilt(
            &template,
            found.name.clone(),
            found.kind,
            span,
            extent(span, found.end),
            owner(found.owner),
            found.exported,
        ));
    }
    facts
        .declarations
        .sort_by_key(|declaration| declaration.span.start);
    unread
}

/// Reads the references and imports in byte ranges the parser skipped,
/// placed at their positions in the whole file. Declarations there are
/// already the walk's.
pub(super) fn reread(
    facts: &mut Facts,
    text: &str,
    language: Language,
    ranges: &[(usize, usize)],
    lines: &Lines<'_>,
) {
    for &(start, end) in ranges {
        let Some(slice) = text.get(start..end) else {
            continue;
        };
        let found = weavatrix_parse::extract(slice, language);
        facts
            .references
            .extend(found.references.into_iter().map(|mut reference| {
                reference.span =
                    lines.span(start + reference.span.start, start + reference.span.end);
                reference
            }));
        facts
            .imports
            .extend(found.imports.into_iter().map(|mut import| {
                import.span = lines.span(start + import.span.start, start + import.span.end);
                import
            }));
    }
}

/// `weavatrix_parse::Declaration` is `#[non_exhaustive]`, so a declaration
/// the parser lost is derived from one it kept, with every field replaced.
fn rebuilt(
    template: &Declaration,
    name: String,
    kind: DeclarationKind,
    span: Span,
    extent: Span,
    owner: Option<String>,
    exported: bool,
) -> Declaration {
    let mut declaration = template.clone();
    declaration.name = name;
    declaration.kind = kind;
    declaration.span = span;
    declaration.extent = extent;
    declaration.owner = owner;
    declaration.exported = exported;
    declaration
}

/// Drops the calls a confused parser read at member names and gives every
/// reference the declaration that really encloses it.
pub(super) fn references(facts: &mut Facts, cursor: &Cursor<'_>, walk: &Walk) {
    let members = walk
        .found
        .iter()
        .filter(|found| found.member && found.kind == DeclarationKind::Method)
        .map(|found| (cursor.tokens[found.name_token].start, found.name.as_str()))
        .collect::<BTreeMap<_, _>>();
    facts.references.retain(|reference| {
        reference.kind != ReferenceKind::Call
            || members.get(&reference.span.start) != Some(&reference.name.as_str())
    });
    for reference in &mut facts.references {
        let Some(token) = cursor.holding(reference.span.start) else {
            continue;
        };
        let (owner, head) = walk.owners[token];
        // Type annotations in a constructor's parameters couple the class,
        // which is what the parser reports for them.
        let id = if reference.kind == ReferenceKind::Uses {
            head
        } else {
            owner
        };
        reference.owner = (id != MODULE).then(|| walk.names[id as usize].clone());
    }
}

/// Ends every span after its last character.
pub(super) fn close_spans(facts: &mut Facts, lines: &Lines<'_>) {
    for declaration in &mut facts.declarations {
        lines.close(&mut declaration.span);
        lines.close(&mut declaration.extent);
    }
    for reference in &mut facts.references {
        lines.close(&mut reference.span);
    }
    for import in &mut facts.imports {
        lines.close(&mut import.span);
    }
}
