//! Exact reads of a string option from a literal object, with its default.

use super::source::Source;
use std::ops::Range;

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
pub(super) struct Field {
    pub(super) name: String,
    default: String,
}

pub(super) fn selector(source: &Source, span: &Range<usize>) -> Option<Field> {
    let first = span.start;
    let shape = [
        (1, "["),
        (3, "]"),
        (4, "."),
        (5, "as_str"),
        (6, "("),
        (7, ")"),
        (8, "."),
        (9, "unwrap_or"),
        (10, "("),
        (12, ")"),
    ];
    if span.len() != 13
        || !shape
            .iter()
            .all(|(offset, text)| source.at(first + offset) == *text)
    {
        return None;
    }
    Some(Field {
        name: source.literal(first + 2)?.to_owned(),
        default: source.literal(first + 11)?.to_owned(),
    })
}

impl Field {
    /// Literal fields are last-write-wins. An unrecognized key or member may
    /// override the requested field, so an object spread cannot prove it.
    pub(super) fn read<'a>(
        &'a self,
        source: &'a Source,
        value: &Range<usize>,
    ) -> Option<(&'a str, usize)> {
        let first = value.start;
        let open = if source.at(first) == "json"
            && source.at(first + 1) == "!"
            && source.at(first + 2) == "("
            && source.close(first + 2)? + 1 == value.end
        {
            first + 3
        } else {
            first
        };
        let end = source.close(open)?;
        if source.at(open) != "{" || end + 1 + usize::from(open != first) != value.end {
            return None;
        }
        let mut found = Some((self.default.as_str(), open));
        let mut key = open + 1;
        for next in source
            .top_level(key..end)
            .filter(|index| source.at(*index) == ",")
            .chain(std::iter::once(end))
        {
            if key == next {
                break;
            }
            let name = source
                .literal(key)
                .or_else(|| source.identifier(key).then(|| source.at(key)))?;
            if source.at(key + 1) != ":" {
                return None;
            }
            if name == self.name {
                found = (key + 3 == next)
                    .then(|| source.literal(key + 2).map(|literal| (literal, key + 2)))
                    .flatten();
            }
            key = next + 1;
        }
        found
    }
}
