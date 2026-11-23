use super::super::model::{
    DomainRecord, LinkRecord, WorkflowRecord, configured_with, depends_on_output, reads_field,
    uses_variable,
};
use super::refs::{current_fields, current_input, env_or_var, has_dynamic_node, node_refs};
use weavatrix_graph::NodeKind;

pub(super) fn bind_expression(
    workflow: &mut WorkflowRecord,
    owner: &str,
    expression: &str,
    span: &weavatrix_graph::SourceSpan,
) {
    workflow.coverage.expressions_seen += 1;
    let refs = node_refs(expression);
    let mut unresolved = false;
    if refs.is_empty() && has_dynamic_node(expression) {
        unresolved = true;
        workflow.domains.push(DomainRecord {
            owner: owner.to_owned(),
            name: "unresolved:dynamic_node".into(),
            kind: NodeKind::Unknown,
            relation: depends_on_output(),
            span: span.clone(),
        });
    }
    for reference in refs {
        let config_only = matches!(reference.selector.as_str(), "params" | "isExecuted");
        let mut targets = workflow
            .nodes
            .iter()
            .filter(|node| node.name == reference.name);
        if let (Some(target), None) = (targets.next(), targets.next()) {
            workflow.links.push(LinkRecord {
                from: owner.to_owned(),
                to: target.key.clone(),
                kind: if config_only {
                    configured_with()
                } else {
                    depends_on_output()
                },
                span: span.clone(),
                detail: reference.selector.clone(),
            });
        } else {
            // No node, or several nodes sharing the display name.
            unresolved = true;
            workflow.domains.push(DomainRecord {
                owner: owner.to_owned(),
                name: format!("unresolved:{}", reference.name),
                kind: NodeKind::Unknown,
                relation: depends_on_output(),
                span: span.clone(),
            });
        }
        if let Some(field) = reference.field {
            workflow.domains.push(DomainRecord {
                owner: owner.to_owned(),
                name: format!("{}.{field}", reference.name),
                kind: NodeKind::Column,
                relation: reads_field(),
                span: span.clone(),
            });
        } else if reference.dynamic_key {
            workflow.domains.push(DomainRecord {
                owner: owner.to_owned(),
                name: format!("{}.json:unresolved_key", reference.name),
                kind: NodeKind::Unknown,
                relation: reads_field(),
                span: span.clone(),
            });
        }
    }
    // Resolved means nothing in the expression was left unattributed, so
    // `resolved < seen` always has an `unresolved:` label behind it.
    if !unresolved {
        workflow.coverage.expressions_resolved += 1;
    }
    if current_input(expression) {
        // `$json` reads whatever feeds the main input. The connection already
        // records that dependency, so no owner-to-owner edge (a false cycle).
        for field in current_fields(expression) {
            workflow.domains.push(DomainRecord {
                owner: owner.to_owned(),
                name: field,
                kind: NodeKind::Column,
                relation: reads_field(),
                span: span.clone(),
            });
        }
    }
    for variable in env_or_var(expression) {
        workflow.domains.push(DomainRecord {
            owner: owner.to_owned(),
            name: variable,
            kind: NodeKind::ConfigKey,
            relation: uses_variable(),
            span: span.clone(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{has_dynamic_node, node_refs};

    #[test]
    fn item_and_first_are_distinct_selectors() {
        let first = node_refs("$('Load Customer').item.json.email");
        assert_eq!(first[0].name, "Load Customer");
        assert_eq!(first[0].selector, "linked-item");
        assert_eq!(first[0].field.as_deref(), Some("email"));
        let nested = node_refs("$('Load Customer').item.json.customer.email");
        assert_eq!(nested[0].field.as_deref(), Some("customer.email"));
        let literal = node_refs("$('Load Customer').item.json[\"customer\"]");
        assert_eq!(literal[0].field.as_deref(), Some("customer"));
        assert!(!literal[0].dynamic_key);
        let second = node_refs("$('Load Customer').first().json.id");
        assert_eq!(second[0].selector, "first");
        assert_eq!(second[0].field.as_deref(), Some("id"));
        assert!(has_dynamic_node("$(prefix + suffix).item.json.id"));
        assert!(!has_dynamic_node("$('Load Customer').item.json[fieldName]"));
    }

    #[test]
    fn legacy_node_and_items_refs_resolve() {
        let node = node_refs("$node[\"Legacy Src\"].json.body.id");
        assert_eq!(node[0].name, "Legacy Src");
        assert_eq!(node[0].field.as_deref(), Some("body.id"));
        let items = node_refs("$items(\"Legacy Src\")[0].json.x");
        assert_eq!(items[0].name, "Legacy Src");
        assert_eq!(items[0].field.as_deref(), Some("x"));
        let all = node_refs("$('Legacy Src').all()[0].json.z");
        assert_eq!(all[0].selector, "all");
        assert_eq!(all[0].field.as_deref(), Some("z"));
    }

    #[test]
    fn two_static_node_refs_in_one_expression_are_kept() {
        let refs = node_refs("$('Customer').item.json.email + $('Manager').first().json.name");
        assert_eq!(refs.len(), 2);
        assert_eq!(refs[0].name, "Customer");
        assert_eq!(refs[0].field.as_deref(), Some("email"));
        assert_eq!(refs[1].name, "Manager");
        assert_eq!(refs[1].selector, "first");
        assert_eq!(refs[1].field.as_deref(), Some("name"));
    }

    #[test]
    fn a_quoted_string_does_not_invent_a_node_ref() {
        let refs = node_refs("\"$('Ghost').item.json.x\" + $('Real').item.json.y");
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].name, "Real");
    }
}
