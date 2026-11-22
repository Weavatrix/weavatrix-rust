//! Line-free identity for snapshot-to-snapshot comparisons.
//!
//! A symbol id carries its start line and column
//! (`symbol:src/x.rs#function:foo@45:15`), and an owner-scoped domain id
//! embeds its owner's id, position included. One line inserted above a
//! declaration therefore gives it a new id, and a comparison by id alone
//! reports a removal and an addition for a declaration that only moved.
//!
//! The ids stay as they are: every other tool addresses nodes by them. A
//! comparison instead pairs the nodes only one side has. Two passes, each
//! refusing to guess:
//!
//! 1. Same file, kind and line-free identity. When several nodes of one file
//!    share that identity, a node whose content has exactly one counterpart
//!    pairs with it; the rest pair in order of occurrence only when both sides
//!    are left with the same number. Otherwise they stay removed and added.
//! 2. Across files and names: the one removed and the one added declaration
//!    with the same kind and the same declaration-text fingerprint, when no
//!    other unpaired declaration on either side has that fingerprint.

use std::borrow::Cow;
use std::collections::BTreeMap;
use weavatrix_graph::{AttributeValue, Node};

#[cfg(test)]
mod tests;

/// Why a removed node and an added node were taken to be one node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::operations) enum Basis {
    /// Same file, kind and line-free identity.
    Location,
    /// The only unpaired declaration on each side with this source text.
    Content,
}

pub(in crate::operations) struct Pair<'g> {
    pub before: &'g Node,
    pub after: &'g Node,
    pub basis: Basis,
}

/// The pairs, and the nodes that stay removed or added, in input order.
pub(in crate::operations) struct Matching<'g> {
    pub pairs: Vec<Pair<'g>>,
    pub removed: Vec<&'g Node>,
    pub added: Vec<&'g Node>,
}

/// Pairs nodes only the baseline has with nodes only the candidate has.
pub(in crate::operations) fn pair<'g>(removed: &[&'g Node], added: &[&'g Node]) -> Matching<'g> {
    let mut before_used = vec![false; removed.len()];
    let mut after_used = vec![false; added.len()];
    let mut pairs = Vec::new();
    let after_groups = groups(added);
    for (key, before) in groups(removed) {
        let Some(after) = after_groups.get(&key) else {
            continue;
        };
        for (left, right) in pair_group(removed, added, &before, after) {
            before_used[left] = true;
            after_used[right] = true;
            pairs.push(Pair {
                before: removed[left],
                after: added[right],
                basis: Basis::Location,
            });
        }
    }
    for (left, right) in pair_by_content(removed, added, &before_used, &after_used) {
        before_used[left] = true;
        after_used[right] = true;
        pairs.push(Pair {
            before: removed[left],
            after: added[right],
            basis: Basis::Content,
        });
    }
    Matching {
        pairs,
        removed: unused(removed, &before_used),
        added: unused(added, &after_used),
    }
}

/// The id without the start position it encodes. Ids that encode none come
/// back unchanged.
pub(in crate::operations) fn line_free_id(id: &str) -> Cow<'_, str> {
    if id.starts_with("symbol:") {
        return match id.rsplit_once('@') {
            Some((head, position)) if is_position(position, ':') => Cow::Borrowed(head),
            _ => Cow::Borrowed(id),
        };
    }
    let Some((name, owner)) = id
        .strip_prefix("domain:")
        .and_then(|rest| rest.split_once('@'))
    else {
        return Cow::Borrowed(id);
    };
    let (owner, ordinal) = match owner.rsplit_once('~') {
        Some((head, number)) if digits(number) => (head, &owner[head.len()..]),
        _ => (owner, ""),
    };
    // A sanitized symbol owner ends in `_<line>_<column>`.
    let stripped = owner
        .strip_prefix("symbol_")
        .and_then(|_| owner.rsplit_once('_'))
        .filter(|(_, column)| digits(column))
        .and_then(|(rest, _)| rest.rsplit_once('_'))
        .filter(|(_, line)| digits(line))
        .map(|(rest, _)| rest);
    match stripped {
        Some(owner) => Cow::Owned(format!("domain:{name}@{owner}{ordinal}")),
        None => Cow::Borrowed(id),
    }
}

/// Everything but the id and the line: label, kind, language, the attributes
/// (only the file-level `content_hash` is ignored) and the start column. For
/// a declaration the attributes include its source fingerprint, the text from
/// its name to its end; the column catches what that text leaves out, such as
/// `fn f` becoming `pub(super) fn f` on the same line.
pub(in crate::operations) fn same_content(before: &Node, after: &Node) -> bool {
    before.label == after.label && same_body(before, after) && same_column(before, after)
}

/// Kind, language and attributes, without the label or the position.
pub(in crate::operations) fn same_body(before: &Node, after: &Node) -> bool {
    before.kind == after.kind
        && before.language == after.language
        && compared(before).eq(compared(after))
}

/// Whether both start at the same column: the text before the name on the
/// declaration line is unchanged unless the indentation changed with it.
pub(in crate::operations) fn same_column(before: &Node, after: &Node) -> bool {
    let column = |node: &Node| node.span.as_ref().map(|span| span.start.column);
    column(before) == column(after)
}

fn compared(node: &Node) -> impl Iterator<Item = (&String, &AttributeValue)> {
    node.attributes
        .iter()
        .filter(|(name, _)| name.as_str() != "content_hash")
}

type GroupKey = (String, String, Option<String>);

fn groups(nodes: &[&Node]) -> BTreeMap<GroupKey, Vec<usize>> {
    let mut groups = BTreeMap::<GroupKey, Vec<usize>>::new();
    for (index, node) in nodes.iter().enumerate() {
        let key = (
            line_free_id(node.id.as_str()).into_owned(),
            node.kind.as_str().to_owned(),
            crate::operations::node_path(node).map(str::to_owned),
        );
        groups.entry(key).or_default().push(index);
    }
    for members in groups.values_mut() {
        members.sort_by_key(|index| (occurrence(nodes[*index]), *index));
    }
    groups
}

fn occurrence(node: &Node) -> (u32, u32) {
    node.span.as_ref().map_or((u32::MAX, u32::MAX), |span| {
        (span.start.line, span.start.column)
    })
}

/// One identity group: unambiguous content matches first, then order of
/// occurrence when both sides are left with the same number of nodes.
fn pair_group(
    removed: &[&Node],
    added: &[&Node],
    before: &[usize],
    after: &[usize],
) -> Vec<(usize, usize)> {
    let mut pairs = Vec::new();
    let mut before_taken = vec![false; before.len()];
    let mut after_taken = vec![false; after.len()];
    for (left_at, &left) in before.iter().enumerate() {
        let mut matches = after
            .iter()
            .enumerate()
            .filter(|(_, right)| same_content(removed[left], added[**right]));
        let (Some((right_at, &right)), None) = (matches.next(), matches.next()) else {
            continue;
        };
        let counterparts = before
            .iter()
            .filter(|other| same_content(removed[**other], added[right]))
            .count();
        if counterparts == 1 {
            before_taken[left_at] = true;
            after_taken[right_at] = true;
            pairs.push((left, right));
        }
    }
    let rest_before = untaken(before, &before_taken);
    let rest_after = untaken(after, &after_taken);
    if rest_before.len() == rest_after.len() {
        pairs.extend(rest_before.into_iter().zip(rest_after));
    }
    pairs
}

fn untaken(members: &[usize], taken: &[bool]) -> Vec<usize> {
    members
        .iter()
        .zip(taken)
        .filter(|(_, taken)| !**taken)
        .map(|(member, _)| *member)
        .collect()
}

/// Declarations with the same text that changed file or name. Only a
/// fingerprint that exactly one unpaired node on each side carries counts.
fn pair_by_content(
    removed: &[&Node],
    added: &[&Node],
    before_used: &[bool],
    after_used: &[bool],
) -> Vec<(usize, usize)> {
    let before = by_fingerprint(removed, before_used);
    let after = by_fingerprint(added, after_used);
    before
        .into_iter()
        .filter_map(
            |(key, left)| match (left.as_slice(), after.get(&key)?.as_slice()) {
                ([left], [right]) if same_body(removed[*left], added[*right]) => {
                    Some((*left, *right))
                }
                _ => None,
            },
        )
        .collect()
}

fn by_fingerprint<'g>(
    nodes: &[&'g Node],
    used: &[bool],
) -> BTreeMap<(&'g str, &'g str), Vec<usize>> {
    let mut groups = BTreeMap::<(&str, &str), Vec<usize>>::new();
    for (index, node) in nodes.iter().enumerate() {
        if used[index] {
            continue;
        }
        if let Some(AttributeValue::String(print)) = node.attributes.get("source_fingerprint") {
            groups
                .entry((node.kind.as_str(), print.as_str()))
                .or_default()
                .push(index);
        }
    }
    groups
}

fn unused<'g>(nodes: &[&'g Node], used: &[bool]) -> Vec<&'g Node> {
    nodes
        .iter()
        .zip(used)
        .filter(|(_, used)| !**used)
        .map(|(node, _)| *node)
        .collect()
}

fn is_position(text: &str, separator: char) -> bool {
    text.split_once(separator)
        .is_some_and(|(line, column)| digits(line) && digits(column))
}

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}
