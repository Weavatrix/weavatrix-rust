use super::{Basis, line_free_id, pair};
use weavatrix_graph::{Node, NodeKind, SourcePosition, SourceSpan};

fn declared(file: &str, name: &str, line: u32, text: &str) -> Node {
    Node::new(
        format!("symbol:{file}#function:{name}@{line}:4"),
        name,
        NodeKind::Function,
    )
    .unwrap()
    .with_span(SourceSpan::new(
        file,
        SourcePosition::new(line, 4),
        SourcePosition::new(line + 2, 2),
    ))
    .with_attribute("source_fingerprint", text)
}

fn ids<'a>(nodes: &[&'a Node]) -> Vec<&'a str> {
    nodes.iter().map(|node| node.id.as_str()).collect()
}

#[test]
fn line_free_ids_drop_only_the_encoded_position() {
    assert_eq!(
        line_free_id("symbol:src/x.rs#function:foo@45:15"),
        "symbol:src/x.rs#function:foo"
    );
    assert_eq!(
        line_free_id(
            "domain:unknown:package_src@symbol_src_mod.rs_agent.registration_change_impact_226_10"
        ),
        "domain:unknown:package_src@symbol_src_mod.rs_agent.registration_change_impact"
    );
    assert_eq!(
        line_free_id("domain:unknown:a@symbol_src_x.rs_function_f_3_1~2"),
        "domain:unknown:a@symbol_src_x.rs_function_f~2"
    );
    for unchanged in [
        "file:src/x_1_2.rs",
        "domain:endpoint:GET__health",
        "domain:config_key:port@file_src_x_1_2",
        "symbol:src/x.rs#function:foo@bar",
    ] {
        assert_eq!(line_free_id(unchanged), unchanged);
    }
}

#[test]
fn a_shifted_declaration_pairs_and_a_real_removal_does_not() {
    let moved_before = declared("src/a.rs", "keep", 10, "fn keep");
    let gone = declared("src/a.rs", "gone", 20, "fn gone");
    let moved_after = declared("src/a.rs", "keep", 12, "fn keep");
    let born = declared("src/a.rs", "born", 30, "fn born");
    let matching = pair(&[&moved_before, &gone], &[&moved_after, &born]);
    assert_eq!(matching.pairs.len(), 1);
    assert_eq!(
        matching.pairs[0].before.id.as_str(),
        moved_before.id.as_str()
    );
    assert_eq!(matching.pairs[0].after.id.as_str(), moved_after.id.as_str());
    assert_eq!(matching.pairs[0].basis, Basis::Location);
    assert_eq!(ids(&matching.removed), [gone.id.as_str()]);
    assert_eq!(ids(&matching.added), [born.id.as_str()]);
}

#[test]
fn namesakes_pair_by_content_then_by_order_of_occurrence() {
    // Two `new` in one file: the first only moved, the second changed body.
    let first = declared("src/a.rs", "new", 100, "fn new A");
    let second = declared("src/a.rs", "new", 9, "fn new B");
    let first_after = declared("src/a.rs", "new", 104, "fn new A");
    let second_after = declared("src/a.rs", "new", 11, "fn new B2");
    let matching = pair(&[&first, &second], &[&second_after, &first_after]);
    let mut pairs = matching
        .pairs
        .iter()
        .map(|item| (item.before.id.as_str(), item.after.id.as_str()))
        .collect::<Vec<_>>();
    pairs.sort_unstable();
    assert_eq!(
        pairs,
        [
            (first.id.as_str(), first_after.id.as_str()),
            (second.id.as_str(), second_after.id.as_str())
        ]
    );
    assert!(matching.removed.is_empty() && matching.added.is_empty());
}

#[test]
fn an_uneven_group_without_a_unique_content_match_stays_unpaired() {
    let one = declared("src/a.rs", "new", 5, "fn new A");
    let two = declared("src/a.rs", "new", 9, "fn new B");
    let only = declared("src/a.rs", "new", 7, "fn new C");
    let matching = pair(&[&one, &two], &[&only]);
    assert!(matching.pairs.is_empty());
    assert_eq!(matching.removed.len(), 2);
    assert_eq!(matching.added.len(), 1);
}

#[test]
fn a_unique_identical_declaration_in_another_file_is_a_move() {
    let before = declared("src/model.rs", "entity_id", 340, "fn entity_id");
    let after = declared("src/model/lookup.rs", "entity_id", 12, "fn entity_id");
    let matching = pair(&[&before], &[&after]);
    assert_eq!(matching.pairs.len(), 1);
    assert_eq!(matching.pairs[0].basis, Basis::Content);

    // Two candidates with the same text: which one moved is unknown.
    let twin = declared("src/other.rs", "entity_id", 3, "fn entity_id");
    let ambiguous = pair(&[&before], &[&after, &twin]);
    assert!(ambiguous.pairs.is_empty());
    assert_eq!(ambiguous.added.len(), 2);

    // Different text in another file is a removal and an addition.
    let rewritten = declared("src/model/lookup.rs", "entity_id", 12, "fn entity_id2");
    assert!(pair(&[&before], &[&rewritten]).pairs.is_empty());
}

#[test]
fn a_new_start_column_is_not_identical_content() {
    // `fn keep` became `pub(super) fn keep`: the fingerprint starts at the
    // name, so only the column shows the visibility change.
    let before = declared("src/a.rs", "keep", 10, "fn keep");
    let mut after = declared("src/a.rs", "keep", 12, "fn keep");
    if let Some(span) = after.span.as_mut() {
        span.start.column = 15;
    }
    let matching = pair(&[&before], &[&after]);
    assert_eq!(matching.pairs.len(), 1, "still one declaration");
    assert!(!super::same_content(&before, &after));
    assert!(super::same_body(&before, &after));
}

#[test]
fn owner_scoped_domain_nodes_follow_their_owner() {
    let node = |owner_line: u32, line: u32| {
        Node::new(
            format!("domain:unknown:pkg@symbol_src_mod.rs_agent.registration_x_{owner_line}_10"),
            "package:src",
            NodeKind::Unknown,
        )
        .unwrap()
        .with_span(SourceSpan::new(
            "src/mod.rs",
            SourcePosition::new(line, 10),
            SourcePosition::new(line, 20),
        ))
    };
    let before = node(226, 226);
    let after = node(235, 235);
    let matching = pair(&[&before], &[&after]);
    assert_eq!(matching.pairs.len(), 1);
    assert!(super::same_content(&before, &after));
}
