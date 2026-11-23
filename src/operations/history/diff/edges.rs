//! Edge churn between two graphs once paired nodes are given one identity.
//!
//! An edge names its endpoints by id and carries the source position it was
//! read from. A declaration that moved down one line therefore re-creates
//! every edge it owns. Baseline endpoints are first renamed to the candidate
//! ids they were paired with; an edge then equal in every field is
//! unchanged, and one that differs only in its provenance line and column is
//! a line shift. What is left was really added or removed.

use std::collections::BTreeMap;
use weavatrix_graph::{
    AttributeValue, Confidence, Edge, EdgeKind, EvidenceKind, Graph, Provenance,
};

pub(super) struct EdgeDelta<'g> {
    pub added: Vec<&'g Edge>,
    pub removed: Vec<&'g Edge>,
    pub line_shifted: usize,
}

type Attributes = BTreeMap<String, AttributeValue>;
type Exact<'g> = (
    &'g str,
    &'g str,
    &'g EdgeKind,
    &'g Provenance,
    &'g Attributes,
);
type Loose<'g> = (
    (&'g str, &'g str, &'g EdgeKind),
    (&'g str, &'g EvidenceKind, &'g Confidence),
    (Option<&'g str>, Option<&'g str>),
    &'g Attributes,
);

pub(super) fn classify<'g>(
    (baseline, target): (&'g Graph, &'g Graph),
    renamed: &BTreeMap<&'g str, &'g str>,
    scope: Option<&super::Scope>,
) -> EdgeDelta<'g> {
    let kept = |edge: &&Edge| super::scope::keeps_edge(scope, (baseline, target), edge);
    let rename = |id: &'g str| renamed.get(id).copied().unwrap_or(id);
    let mut exact = BTreeMap::<Exact<'g>, Vec<&'g Edge>>::new();
    for edge in target.edges().iter().filter(kept) {
        exact
            .entry(exact_key(edge, edge.source.as_str(), edge.target.as_str()))
            .or_default()
            .push(edge);
    }
    let mut base_rest = Vec::new();
    for edge in baseline.edges().iter().filter(kept) {
        let key = exact_key(
            edge,
            rename(edge.source.as_str()),
            rename(edge.target.as_str()),
        );
        if exact.get_mut(&key).and_then(Vec::pop).is_none() {
            base_rest.push((key, edge));
        }
    }
    let mut loose = BTreeMap::<Loose<'g>, Vec<&'g Edge>>::new();
    for (key, edges) in exact {
        for edge in edges {
            loose
                .entry(loose_key(key.0, key.1, edge))
                .or_default()
                .push(edge);
        }
    }
    let mut delta = EdgeDelta {
        added: Vec::new(),
        removed: Vec::new(),
        line_shifted: 0,
    };
    for (key, edge) in base_rest {
        if loose
            .get_mut(&loose_key(key.0, key.1, edge))
            .and_then(Vec::pop)
            .is_some()
        {
            delta.line_shifted += 1;
        } else {
            delta.removed.push(edge);
        }
    }
    delta.added = loose.into_values().flatten().collect();
    delta.added.sort_unstable();
    delta.removed.sort_unstable();
    delta
}

fn exact_key<'g>(edge: &'g Edge, source: &'g str, target: &'g str) -> Exact<'g> {
    (
        source,
        target,
        &edge.kind,
        &edge.provenance,
        &edge.attributes,
    )
}

/// Every field but the provenance's line and column; its file still counts.
fn loose_key<'g>(source: &'g str, target: &'g str, edge: &'g Edge) -> Loose<'g> {
    let provenance = &edge.provenance;
    (
        (source, target, &edge.kind),
        (
            provenance.extractor.as_str(),
            &provenance.evidence,
            &provenance.confidence,
        ),
        (
            provenance.span.as_ref().map(|span| span.file.as_str()),
            provenance.detail.as_deref(),
        ),
        &edge.attributes,
    )
}
