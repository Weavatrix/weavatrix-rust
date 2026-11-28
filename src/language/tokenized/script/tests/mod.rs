mod values;

use super::super::TokenizedAdapter;
use crate::language::{FileFacts, LanguageAdapter, ReferenceFact, SourceFile, SymbolFact};
use weavatrix_graph::{EdgeKind, NodeKind};

fn parse(path: &str, text: &str) -> FileFacts {
    let extension = path.rsplit('.').next().unwrap_or_default();
    TokenizedAdapter::defaults()
        .find(|adapter| adapter.extensions().contains(&extension))
        .expect("extension is served")
        .parse(SourceFile { path, text })
        .expect("parses")
}

fn symbol<'facts>(facts: &'facts FileFacts, name: &str) -> &'facts SymbolFact {
    facts
        .symbols
        .iter()
        .find(|symbol| symbol.name == name)
        .unwrap_or_else(|| panic!("{name} is a symbol: {:?}", facts.symbols))
}

/// First and last line of a symbol's extent.
fn lines(symbol: &SymbolFact) -> (u32, u32) {
    let extent = symbol.source_extent.as_ref().expect("extent");
    (extent.start.line, extent.end.line)
}

fn calls<'facts>(facts: &'facts FileFacts, name: &str) -> Vec<&'facts ReferenceFact> {
    facts
        .references
        .iter()
        .filter(|reference| reference.kind == EdgeKind::Calls && reference.name == name)
        .collect()
}

fn caller(reference: &ReferenceFact) -> Option<&str> {
    reference.owner.as_ref().map(|owner| owner.name.as_str())
}

#[test]
fn an_expression_arrow_owns_only_its_own_lines() {
    let facts = parse(
        "src/time.js",
        "export const one = (minutes) =>\n    `time(${two(minutes)})`\n\
         export const two = (minutes, groupBy = []) => {\n    return one(minutes)\n}\n\
         export const three = (a, { b } = {}) => {\n    return one(a)\n}\n",
    );
    assert_eq!(lines(symbol(&facts, "one")), (1, 2));
    assert_eq!(lines(symbol(&facts, "two")), (3, 5));
    assert_eq!(lines(symbol(&facts, "three")), (6, 8));
    assert_eq!(symbol(&facts, "three").kind, NodeKind::Function);
    assert_eq!(symbol(&facts, "three").owner, None);
    let callers = calls(&facts, "one")
        .into_iter()
        .map(|reference| caller(reference).unwrap_or("<module>"))
        .collect::<Vec<_>>();
    assert_eq!(callers, ["two", "three"]);
}

#[test]
fn destructured_and_default_parameters_still_declare_functions() {
    let facts = parse(
        "src/flows.js",
        "export const page = ({page, size} = {}) => ({\n    page: parse(page),\n    size,\n})\n\
         export const format = ({_id, ...flow}) => ({id: String(_id), ...flow})\n\
         const pick = async ([first], fallback = make()) => first ?? fallback\n",
    );
    for name in ["page", "format", "pick"] {
        assert_eq!(symbol(&facts, name).kind, NodeKind::Function, "{name}");
        assert_eq!(symbol(&facts, name).owner, None, "{name}");
    }
    assert!(symbol(&facts, "page").exported);
    assert_eq!(lines(symbol(&facts, "page")), (1, 4));
    assert_eq!(lines(symbol(&facts, "format")), (5, 5));
    assert_eq!(
        calls(&facts, "parse").first().copied().and_then(caller),
        Some("page")
    );
    assert_eq!(
        calls(&facts, "make").first().copied().and_then(caller),
        Some("pick")
    );
    assert_eq!(
        calls(&facts, "String").first().copied().and_then(caller),
        Some("format")
    );
}

#[test]
fn nested_and_curried_arrows_end_with_their_expression() {
    let facts = parse(
        "src/curry.ts",
        "export const add = (a: number) => (b: number): number => a + b\n\
         export const rows = (flows = []) =>\n    flows.map((flow) => Object.fromEntries(columns(flow)))\n\
         const ready = (x) => x ? yes(x) : no(x);\n\
         export function after() { return add(1)(2) }\n",
    );
    assert_eq!(lines(symbol(&facts, "add")), (1, 1));
    assert_eq!(lines(symbol(&facts, "rows")), (2, 3));
    assert_eq!(lines(symbol(&facts, "ready")), (4, 4));
    assert_eq!(
        calls(&facts, "columns").first().copied().and_then(caller),
        Some("rows")
    );
    assert_eq!(
        calls(&facts, "no").first().copied().and_then(caller),
        Some("ready")
    );
    assert_eq!(
        calls(&facts, "add").first().copied().and_then(caller),
        Some("after")
    );
    assert_eq!(symbol(&facts, "after").owner, None);
}

#[test]
fn signatures_without_bodies_do_not_own_what_follows() {
    let facts = parse(
        "src/store.ts",
        "export interface Store {\n  load(id: string): Promise<Item>;\n  save(item: Item): void\n}\n\
         export function overload(a: string): void;\n\
         export function overload(a: any) { return helper(a) }\n\
         export class Service {\n  run() {\n    const pick = (x) => x.id\n    return pick(this)\n  }\n\
         \x20 stop() { return cleanup() }\n}\n\
         export const api = { list() { return fetchAll() } }\n",
    );
    for method in ["load", "save", "run", "stop", "list"] {
        assert_eq!(symbol(&facts, method).kind, NodeKind::Method, "{method}");
    }
    assert_eq!(symbol(&facts, "save").owner.as_deref(), Some("Store"));
    assert_eq!(symbol(&facts, "stop").owner.as_deref(), Some("Service"));
    assert_eq!(symbol(&facts, "Service").owner, None);
    assert!(calls(&facts, "save").is_empty(), "a member is not a call");
    assert!(calls(&facts, "stop").is_empty(), "a member is not a call");
    assert_eq!(
        calls(&facts, "cleanup").first().copied().and_then(caller),
        Some("stop")
    );
    assert_eq!(
        calls(&facts, "fetchAll").first().copied().and_then(caller),
        Some("list")
    );
    assert_eq!(lines(symbol(&facts, "pick")), (9, 9));
}

#[test]
fn a_call_inside_a_template_is_placed_on_its_own_name() {
    let text = "const options = (o) => o\nconst text = (m) => m\n\
                export const label = (m, o) =>\n    `time(${text(m, options(o))}) fill(0)`\n";
    let facts = parse("src/label.js", text);
    let call = calls(&facts, "text")[0];
    assert_eq!((call.span.start.line, call.span.start.column), (4, 13));
    assert_eq!(call.span.end.column, 17, "the span ends after the name");
    assert_eq!(caller(call), Some("label"));
    let options = calls(&facts, "options")[0];
    assert_eq!(
        (options.span.start.line, options.span.start.column),
        (4, 21)
    );
    assert!(
        facts
            .references
            .iter()
            .filter(|reference| reference.name == "options")
            .all(|reference| reference.kind == EdgeKind::Calls),
        "a called argument is not also a passed name: {:?}",
        facts.references
    );
}

#[test]
fn a_passed_name_sits_at_its_own_position() {
    let facts = parse(
        "src/routes.js",
        "export function mount(router) {\n  router.get('/items', listItems)\n}\n",
    );
    let passed = facts
        .references
        .iter()
        .find(|reference| reference.name == "listItems")
        .expect("listItems is passed");
    assert_eq!(passed.kind, EdgeKind::References);
    assert_eq!((passed.span.start.line, passed.span.start.column), (2, 24));
    assert_eq!(passed.span.end.column, 33);
    assert_eq!(caller(passed), Some("mount"));
}

#[test]
fn braceless_loop_bodies_declare_no_functions() {
    let facts = parse(
        "scripts/run.mjs",
        "if (args.includes('--list')) {\n    for (const suite of suites) console.log(`${suite.name}`)\n    process.exit(0)\n}\n\
         const selected = args.length\n    ? suites.filter((suite) => args.some((arg) => suite.name === arg))\n    : suites\n\
         function edges(tree) {\n    for (const [from, targets] of Object.entries(tree)) {\n        \
         for (const to of targets) add(`${norm(from)} -> ${norm(to)}`)\n    }\n    return done()\n}\n\
         const both = [...rust].filter((e) => madge.has(e))\n\
         for (let i = 0; i < 3; i++) log(`${i}`)\n\
         while (more()) step(`${next()}`)\n\
         if (finished) report(`${total()}`)\n",
    );
    for name in ["suite", "to", "i"] {
        assert!(
            facts.symbols.iter().all(|symbol| symbol.name != name),
            "{name} is a loop binding, not a symbol: {:?}",
            facts.symbols
        );
    }
    assert_eq!(symbol(&facts, "selected").kind, NodeKind::Constant);
    assert_eq!(lines(symbol(&facts, "edges")), (8, 13));
    assert_eq!(
        calls(&facts, "norm").first().copied().and_then(caller),
        Some("edges")
    );
    assert_eq!(
        calls(&facts, "done").first().copied().and_then(caller),
        Some("edges")
    );
    for name in ["exit", "log", "step", "next", "report", "total"] {
        let call = calls(&facts, name);
        assert_eq!(call.first().copied().map(caller), Some(None), "{name}");
    }
}

#[test]
fn calls_in_a_local_object_literal_belong_to_the_function() {
    let facts = parse(
        "src/params.js",
        "export const config = { mode: pick() }\n\
         const build = (minutes) => {\n    const base = {\n        groupBy: group(minutes),\n    }\n\
         \x20   return { ...base, extra: more() }\n}\n",
    );
    assert_eq!(
        calls(&facts, "pick").first().copied().and_then(caller),
        Some("config")
    );
    assert_eq!(
        calls(&facts, "group").first().copied().and_then(caller),
        Some("build")
    );
    assert_eq!(
        calls(&facts, "more").first().copied().and_then(caller),
        Some("build")
    );
}

#[test]
fn class_field_arrows_end_at_their_line() {
    let facts = parse(
        "src/view.jsx",
        "export class View {\n  handle = (event) =>\n    this.save(event)\n  render() {\n    return draw()\n  }\n}\n",
    );
    assert_eq!(symbol(&facts, "handle").owner.as_deref(), Some("View"));
    assert_eq!(symbol(&facts, "render").kind, NodeKind::Method);
    assert_eq!(
        calls(&facts, "draw").first().copied().and_then(caller),
        Some("render")
    );
}
