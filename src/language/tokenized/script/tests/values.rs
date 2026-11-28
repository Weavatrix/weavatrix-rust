use super::parse;
use weavatrix_graph::EdgeKind;

fn uses(source: &str) -> Vec<(String, u32, Option<String>)> {
    let facts = parse("src/page.js", source);
    facts
        .references
        .iter()
        .filter(|reference| reference.kind == EdgeKind::References)
        .map(|reference| {
            (
                reference.name.clone(),
                reference.span.start.line,
                reference.owner.as_ref().map(|owner| owner.name.clone()),
            )
        })
        .collect()
}

#[test]
fn a_function_named_as_a_value_is_referenced_where_it_is_named() {
    let found = uses(
        "function a() {}\nfunction b() {}\nfunction c() {}\nfunction d() {}\nclass E {}\n\
         function f() {}\nfunction g() {}\n\
         let h;\nh = a;\nconst t = { run: b, c };\nconst list = [d, E];\n\
         function wire() {\n  return h ? f : null;\n}\nexport { g };\nexport default f;\n",
    );
    for expected in [
        ("a", 9, None),
        ("b", 10, Some("t")),
        ("c", 10, Some("t")),
        ("d", 11, None),
        ("E", 11, None),
        ("f", 13, Some("wire")),
        ("g", 15, None),
        ("f", 16, None),
    ] {
        let expected = (
            expected.0.to_owned(),
            expected.1,
            expected.2.map(str::to_owned),
        );
        assert!(found.contains(&expected), "{expected:?} in {found:?}");
    }
}

/// The names of an `import` or `export .. from` clause are the other
/// module's, and a key, a member, a callee or a renamed binding is no value.
#[test]
fn keys_members_calls_bindings_and_foreign_clauses_are_not_value_uses() {
    let found = uses(
        "function a() {}\nfunction b() {}\nfunction c() {}\n\
         const t = { a: 1, b() { return 2; } };\nobj.a;\na();\nregister(c);\n\
         import { a as y } from './x';\nexport { b } from './y';\nlet a2 = 1;\nb = 2;\n",
    );
    assert_eq!(
        found,
        [("c".to_owned(), 7, None)],
        "only the passed name is a reference, once"
    );
}
