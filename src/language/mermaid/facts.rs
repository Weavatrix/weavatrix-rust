use super::model::{
    Diagram, declared_architecture, diagram_kind, element_kind, group_kind, meta_kind,
};
use crate::language::{BoundEdgeFact, DomainFact, FileFacts, SymbolFact, SymbolLocator};
use std::collections::BTreeMap;
use weavatrix_graph::{EdgeKind, NodeKind, SourceSpan};

pub(super) fn to_file_facts(path: &str, diagrams: &[Diagram]) -> FileFacts {
    let mut facts = FileFacts::default();
    for diagram in diagrams {
        emit_diagram(&mut facts, path, diagram);
    }
    facts
}

fn emit_diagram(facts: &mut FileFacts, path: &str, diagram: &Diagram) {
    facts
        .diagnostics
        .extend(diagram.diagnostics.iter().cloned());
    let diagram_symbol = symbol(&diagram.key, diagram_kind(), diagram.span.clone());
    let owner = locator(&diagram_symbol);
    facts.symbols.push(diagram_symbol);
    push_meta(
        facts,
        &owner,
        &diagram.span,
        &[
            format!("kind:{}", diagram.kind),
            format!("direction:{}", empty_or(&diagram.direction, "unspecified")),
            format!("completeness:{}", diagram.completeness.as_str()),
            format!("source:{path}"),
        ],
    );
    let mut locators = BTreeMap::<String, SymbolLocator>::new();
    locators.insert(diagram.key.clone(), owner.clone());
    for group in &diagram.groups {
        let group_symbol = symbol(&group.id, group_kind(), group.span.clone());
        let group_locator = locator(&group_symbol);
        facts
            .bound_edges
            .push(contains(&owner, &group_locator, group.span.clone()));
        locators.insert(group.id.clone(), group_locator);
        facts.symbols.push(group_symbol);
        push_named(
            facts,
            &owner,
            &group.span,
            &format!("group_title:{}", group.title),
            meta_kind(),
            EdgeKind::Configures,
        );
    }
    for element in &diagram.elements {
        let element_symbol = symbol(&element.id, element_kind(), element.span.clone());
        let element_locator = locator(&element_symbol);
        facts
            .bound_edges
            .push(contains(&owner, &element_locator, element.span.clone()));
        locators.insert(element.id.clone(), element_locator.clone());
        facts.symbols.push(element_symbol);
        push_named(
            facts,
            locators.get(&element.id).unwrap_or(&owner),
            &element.span,
            &format!("label:{}", element.label),
            meta_kind(),
            EdgeKind::Configures,
        );
        if let Some(group) = &element.group
            && let Some(group_loc) = locators.get(group)
        {
            facts
                .bound_edges
                .push(contains(group_loc, &element_locator, element.span.clone()));
        }
    }
    for relation in &diagram.relations {
        emit_relation(facts, &locators, relation);
    }
}

fn emit_relation(
    facts: &mut FileFacts,
    locators: &BTreeMap<String, SymbolLocator>,
    relation: &super::model::Relation,
) {
    let Some(from) = locators.get(&relation.from) else {
        return;
    };
    let Some(to) = locators.get(&relation.to) else {
        return;
    };
    facts.bound_edges.push(BoundEdgeFact {
        from: from.clone(),
        to: to.clone(),
        kind: declared_architecture(),
        span: relation.span.clone(),
        detail: format!(
            "{}|{}|{}",
            relation.marker, relation.label, relation.occurrence
        ),
    });
}

fn empty_or<'a>(value: &'a str, fallback: &'a str) -> &'a str {
    if value.is_empty() { fallback } else { value }
}

fn symbol(name: &str, kind: NodeKind, span: SourceSpan) -> SymbolFact {
    SymbolFact {
        name: name.to_owned(),
        kind,
        span,
        test_only: false,
        exported: false,
        source_fingerprint: None,
        source_extent: None,
        owner: None,
    }
}

fn locator(symbol: &SymbolFact) -> SymbolLocator {
    SymbolLocator {
        name: symbol.name.clone(),
        kind: symbol.kind.clone(),
        span: symbol.span.clone(),
    }
}

/// Containment binds exact locators: two fences of one file may reuse an id,
/// and a name-resolved reference would be ambiguous and drop both children.
fn contains(owner: &SymbolLocator, child: &SymbolLocator, span: SourceSpan) -> BoundEdgeFact {
    BoundEdgeFact {
        from: owner.clone(),
        to: child.clone(),
        kind: EdgeKind::Contains,
        span,
        detail: "declared in this diagram".to_owned(),
    }
}

fn push_meta(facts: &mut FileFacts, owner: &SymbolLocator, span: &SourceSpan, names: &[String]) {
    for name in names {
        push_named(facts, owner, span, name, meta_kind(), EdgeKind::Configures);
    }
}

fn push_named(
    facts: &mut FileFacts,
    owner: &SymbolLocator,
    span: &SourceSpan,
    name: &str,
    kind: NodeKind,
    relation: EdgeKind,
) {
    facts.domains.push(DomainFact {
        name: name.to_owned(),
        kind,
        relation,
        span: span.clone(),
        owner: Some(owner.clone()),
    });
}
