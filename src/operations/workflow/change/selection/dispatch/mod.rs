//! Check dispatcher conditions as the reverse call walk crosses each edge.

mod branches;
mod object;
mod source;

use super::super::revisions::RevisionText;
use crate::engine::RepositoryState;
use crate::operations::node_path;
use branches::Branch;
use serde::Serialize;
use source::Source;
use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::ops::Range;
use std::path::Path;
use weavatrix_graph::{Edge, Node, NodeIndex};
use weavatrix_parse::Language;

/// One positional argument, constrained to the literals of the reached arm.
#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
pub(super) struct Need {
    slot: usize,
    keys: Vec<String>,
    field: Option<object::Field>,
}

#[derive(Clone, Eq, PartialEq, Serialize)]
pub(super) struct Proof {
    key: String,
    file: String,
    line: u32,
    column: u32,
    argument: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    field: Option<String>,
}

pub(super) enum Step {
    Reaches(Vec<Need>, Vec<Proof>),
    DifferentKey,
    Unresolved,
}

pub(super) struct Evidence<'state> {
    state: &'state RepositoryState,
    reference: &'state str,
    revision: OnceCell<Option<RevisionText>>,
    sources: BTreeMap<String, Option<Source>>,
    routines: BTreeMap<NodeIndex, Routine>,
}

struct Routine {
    extent: Range<usize>,
    params: Vec<Option<String>>,
    arms: Vec<Branch>,
}

impl Routine {
    fn new(source: &Source, node: &Node) -> Self {
        let extent = node.span.as_ref().map_or(0..0, |span| source.extent(span));
        let params = source.parameters(extent.clone());
        let arms = branches::find(source, extent.clone(), &params);
        Self {
            extent,
            params,
            arms,
        }
    }
}

impl<'state> Evidence<'state> {
    pub(super) fn new(state: &'state RepositoryState, reference: &'state str) -> Self {
        Self {
            state,
            reference,
            revision: OnceCell::new(),
            sources: BTreeMap::new(),
            routines: BTreeMap::new(),
        }
    }

    pub(super) fn cross(
        &mut self,
        index: NodeIndex,
        caller: &Node,
        edge: &Edge,
        needs: &[Need],
    ) -> Step {
        let plain = || {
            if needs.is_empty() {
                Step::Reaches(Vec::new(), Vec::new())
            } else {
                Step::Unresolved
            }
        };
        let Some(path) = node_path(caller) else {
            return plain();
        };
        let entry = self.sources.entry(path.to_owned()).or_insert_with(|| {
            let language = Path::new(path)
                .extension()?
                .to_str()
                .and_then(Language::from_extension)?;
            if !matches!(
                language,
                Language::Rust | Language::JavaScript | Language::TypeScript
            ) {
                return None;
            }
            let text = if self.reference == "WORKTREE" {
                self.state
                    .evidence()
                    .text(path)
                    .map(str::to_owned)
                    .or_else(|| std::fs::read_to_string(self.state.root().join(path)).ok())?
            } else {
                self.revision
                    .get_or_init(|| RevisionText::open(self.state, self.reference))
                    .as_ref()?
                    .text(path)?
            };
            Some(Source::new(text, language))
        });
        let Some(source) = entry else { return plain() };
        let routine = self
            .routines
            .entry(index)
            .or_insert_with(|| Routine::new(source, caller));
        let Some(site) = edge
            .provenance
            .span
            .as_ref()
            .filter(|span| span.file == path)
        else {
            return if routine.arms.is_empty() {
                plain()
            } else {
                Step::Unresolved
            };
        };
        let (mut pending, proofs) = match bind_arguments(source, routine, site, needs) {
            Step::Reaches(pending, proofs) => (pending, proofs),
            other => return other,
        };
        let offset = source.extent(site).start;
        for arm in routine
            .arms
            .iter()
            .filter(|arm| arm.range.contains(&offset))
        {
            let Some(slot) = arm.slot.filter(|_| !arm.keys.is_empty()) else {
                return Step::Unresolved;
            };
            pending.push(Need {
                slot,
                keys: arm.keys.clone(),
                field: arm.field.clone(),
            });
        }
        pending.sort();
        pending.dedup();
        Step::Reaches(pending, proofs)
    }
}

fn bind_arguments(
    source: &Source,
    routine: &Routine,
    site: &weavatrix_graph::SourceSpan,
    needs: &[Need],
) -> Step {
    let mut pending = Vec::new();
    let mut proofs = Vec::new();
    if needs.is_empty() {
        return Step::Reaches(pending, proofs);
    }
    let Some(arguments) = source.arguments_at(site) else {
        return Step::Unresolved;
    };
    for need in needs {
        let Some(part) = arguments.get(need.slot) else {
            return Step::Unresolved;
        };
        let literal = if let Some(field) = &need.field {
            field.read(source, part)
        } else if part.len() == 1 {
            source.literal(part.start).map(|value| (value, part.start))
        } else {
            None
        };
        if let Some((value, token)) = literal {
            if !need.keys.iter().any(|key| key == value) {
                return Step::DifferentKey;
            }
            let at = &source.tokens[token];
            proofs.push(Proof {
                key: value.to_owned(),
                file: site.file.clone(),
                line: at.line,
                column: at.column,
                argument: need.slot + 1,
                field: need.field.as_ref().map(|field| field.name.clone()),
            });
        } else if let Some(slot) = forwarded_parameter(source, routine, part) {
            pending.push(Need {
                slot,
                keys: need.keys.clone(),
                field: need.field.clone(),
            });
        } else {
            return Step::Unresolved;
        }
    }
    Step::Reaches(pending, proofs)
}

fn forwarded_parameter(source: &Source, routine: &Routine, arg: &Range<usize>) -> Option<usize> {
    let token = arg.start + usize::from(source.at(arg.start) == "&");
    if token + 1 != arg.end {
        return None;
    }
    let name = source.at(token);
    if !source.identifier(token) || !source.if_stable(routine.extent.clone(), token, name) {
        return None;
    }
    routine
        .params
        .iter()
        .position(|param| param.as_deref() == Some(name))
}
