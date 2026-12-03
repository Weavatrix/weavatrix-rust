use super::domains::{class_route_prefixes, domain};
use super::kinds::{edge_kind, node_kind, span};
use crate::language::{
    FileFacts, ImportBindingFact, ImportFact, ReferenceFact, SymbolFact, SymbolLocator,
};
use weavatrix_graph::EdgeKind;
use weavatrix_parse::{DeclarationKind, Facts, Token};

fn owner_is_type(facts: &Facts, name: &str) -> bool {
    facts.declarations.iter().any(|declaration| {
        declaration.name == name
            && matches!(
                declaration.kind,
                DeclarationKind::Class
                    | DeclarationKind::Struct
                    | DeclarationKind::Enum
                    | DeclarationKind::Interface
                    | DeclarationKind::Trait
            )
    })
}

fn keep_declaration(facts: &Facts, path: &str, kind: DeclarationKind, owner: Option<&str>) -> bool {
    if !matches!(kind, DeclarationKind::Constant | DeclarationKind::Variable) {
        return true;
    }
    if super::swift::is_source(path) {
        return owner.is_some_and(|name| owner_is_type(facts, name));
    }
    if super::node_http::is_script_source(path) {
        // Module-level bindings are real module symbols (often exported), but
        // a `const`/`let` inside a function is lexical scope: keeping it would
        // offer every same-named local as a repository resolution target.
        return owner.is_none_or(|name| owner_is_type(facts, name));
    }
    true
}

/// Converts parser facts into the language-neutral graph-builder contract.
/// `tokens` is a script file's lite token stream, empty for other languages.
pub(super) fn convert(
    facts: &Facts,
    path: &str,
    text: &str,
    parse: weavatrix_parse::Language,
    tokens: &[Token],
    routes: Option<&super::script::routes::RouteSyntax<'_>>,
) -> FileFacts {
    // protoc-gen-go emits one method per field accessor. The `.proto` file is
    // the contract; these getters would own the method census and the hubs.
    if parse == weavatrix_parse::Language::Go && generated_protobuf_go(path, text) {
        return FileFacts::default();
    }
    let mut converted = FileFacts::default();
    let class_route_prefixes = class_route_prefixes(facts);
    if let Some(routes) = routes {
        converted.script_default_members = routes.default_members();
        routes.add_shorthand_routes(path, &mut converted);
    }

    convert_symbols(facts, path, routes, &mut converted);
    convert_imports(facts, path, &mut converted);

    let go_lines =
        (parse == weavatrix_parse::Language::Go).then(|| text.lines().collect::<Vec<_>>());
    // The script pass already placed each passed name at its own position.
    let expand_name_arguments = !super::is_script(parse);
    for reference in &facts.references {
        let (receiver, qualified) = selector(go_lines.as_deref(), reference);
        let fallback = routes.and_then(|routes| routes.callback_owner(reference));
        let owner = reference_owner(facts, reference, fallback, path);
        let previous_domains = converted.domains.len();
        domain(
            reference,
            (path, text),
            facts,
            &class_route_prefixes,
            &mut converted,
        );
        if converted.domains.len() > previous_domains
            && let Some(route) = routes.and_then(|routes| routes.entry(reference, path))
        {
            let name = &mut converted.domains[previous_domains].name;
            if let Some((method, _)) = name.split_once(' ')
                && let Some(argument) = reference.string_arguments.first()
            {
                *name = format!("{method} {argument}");
            }
            converted.route_handlers.push(route);
        }
        converted.references.push(ReferenceFact {
            name: reference.name.clone(),
            kind: edge_kind(reference.kind),
            receiver,
            qualified,
            span: span(&reference.span, path),
            owner: owner.clone(),
        });
        // A bare name passed to another call is runtime use even though the
        // callee, rather than this call site, may invoke it. The lossless
        // parser preserves these bindings (`register(handler)`,
        // `router.get(path, handler)`); keep them as reference evidence rather
        // than incorrectly classifying the supplied function as dead code.
        if !expand_name_arguments {
            continue;
        }
        converted
            .references
            .extend(reference.name_arguments.iter().map(|name| ReferenceFact {
                name: name.clone(),
                kind: EdgeKind::References,
                receiver: None,
                qualified: false,
                span: span(&reference.span, path),
                owner: owner.clone(),
            }));
    }
    if super::swift::is_source(path) {
        super::swift::apply_http_methods(facts, path, &mut converted.domains);
    }
    if super::node_http::is_script_source(path) {
        super::node_http::apply(path, text, tokens, &mut converted);
    }
    super::next_route::apply(path, facts, &mut converted);
    super::next_route::apply_actions(path, text, facts, &mut converted);
    if parse == weavatrix_parse::Language::Go {
        super::go_grpc::apply(path, text, facts, &mut converted);
    }

    converted
}

fn convert_symbols(
    facts: &Facts,
    path: &str,
    routes: Option<&super::script::routes::RouteSyntax<'_>>,
    converted: &mut FileFacts,
) {
    for declaration in &facts.declarations {
        if !keep_declaration(facts, path, declaration.kind, declaration.owner.as_deref()) {
            continue;
        }
        converted.symbols.push(SymbolFact {
            name: declaration.name.clone(),
            kind: node_kind(declaration.kind),
            span: span(&declaration.span, path),
            test_only: facts.declaration_is_test_only(declaration.span),
            exported: declaration.exported,
            source_fingerprint: None,
            source_extent: Some(span(
                &routes
                    .and_then(|routes| routes.callback_extent(declaration.span))
                    .unwrap_or(declaration.extent),
                path,
            )),
            owner: declaration.owner.clone(),
        });
    }
}

fn convert_imports(facts: &Facts, path: &str, converted: &mut FileFacts) {
    for import in &facts.imports {
        let bindings = import
            .bindings
            .iter()
            .map(|binding| ImportBindingFact {
                imported: binding.imported.clone(),
                local: binding.local.clone(),
            })
            .collect();
        let fact = if import.type_only {
            ImportFact::type_only(import.specifier.clone(), span(&import.span, path))
        } else {
            ImportFact::new(import.specifier.clone(), span(&import.span, path))
        }
        .with_bindings(bindings);
        if import.reexport {
            converted.reexports.push(fact);
        } else {
            converted.imports.push(fact);
        }
    }
}

/// The declaration that encloses a reference, as a symbol locator.
fn reference_owner(
    facts: &Facts,
    reference: &weavatrix_parse::Reference,
    fallback: Option<&str>,
    path: &str,
) -> Option<SymbolLocator> {
    let name = reference.owner.as_deref().or(fallback)?;
    facts
        .declarations
        .iter()
        .find(|declaration| declaration.name == name)
        .map(|declaration| SymbolLocator {
            name: declaration.name.clone(),
            kind: node_kind(declaration.kind),
            span: span(&declaration.span, path),
        })
}

/// The receiver and selector flag of a reference: Go lines decide whether a
/// name is a member; every other language keeps what the parser recorded.
fn selector(
    go_lines: Option<&[&str]>,
    reference: &weavatrix_parse::Reference,
) -> (Option<String>, bool) {
    match go_lines {
        Some(lines) => go_selector(lines, &reference.span, reference.receiver.as_deref()),
        None => (reference.receiver.clone(), reference.receiver.is_some()),
    }
}

/// The receiver and selector flag of a Go reference, read from the source.
///
/// Only a `.` before the name makes it a member. Go has no `::`, so a name
/// after `key:` or `case int:` is a value (`b: newBudget(x)`), not a member of
/// the word before the colon. gofmt puts a broken selector's dot at the end of
/// the previous line (`NewPacket(h).` then `Templates(..)`), which still makes
/// the name a member, of a receiver the line does not show.
fn go_selector(
    lines: &[&str],
    at: &weavatrix_parse::Span,
    receiver: Option<&str>,
) -> (Option<String>, bool) {
    let row = (at.line.saturating_sub(1) as usize).min(lines.len());
    let prefix = lines.get(row).map_or_else(String::new, |line| {
        line.chars()
            .take(at.column.saturating_sub(1) as usize)
            .collect()
    });
    let before = prefix.trim_end().chars().last().or_else(|| {
        lines[..row]
            .iter()
            .map(|line| go_code(line).trim_end())
            .rfind(|line| !line.is_empty())
            .and_then(|line| line.chars().last())
    });
    match before {
        Some('.') => (receiver.map(str::to_owned), true),
        Some(':') => (None, false),
        _ => (receiver.map(str::to_owned), receiver.is_some()),
    }
}

/// A line without its `//` comment.
fn go_code(line: &str) -> &str {
    if line.trim_start().starts_with("//") {
        return "";
    }
    line.find(" //")
        .or_else(|| line.find("\t//"))
        .map_or(line, |comment| &line[..comment])
}

fn generated_protobuf_go(path: &str, text: &str) -> bool {
    let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
    if file.ends_with(".pb.go") {
        return true;
    }
    let head = text
        .chars()
        .take(512)
        .collect::<String>()
        .to_ascii_lowercase();
    head.contains("protoc-gen-go")
}
