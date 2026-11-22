//! Rust expressions written inside macro invocations whose grammar is known.
//!
//! A macro body is opaque tokens to the parser, so a call inside one is lost
//! unless the macro's grammar is read here. Only macros whose arguments are
//! plain expressions are read: the formatting and assertion macros, `vec!`,
//! and `json!` (`serde_json`, `blazingly_json`), whose values are expressions
//! inside a JSON-shaped object and array grammar. Any other macro stays
//! opaque, because guessing that its tokens are calls invents edges.

use proc_macro2::{TokenStream, TokenTree};
use syn::parse::{ParseStream, Parser};
use syn::punctuated::Punctuated;
use syn::{Expr, Token, token};

/// Macros whose arguments are comma-separated expressions.
const EXPRESSION_LISTS: &[&str] = &[
    "assert",
    "assert_eq",
    "assert_ne",
    "dbg",
    "debug_assert",
    "debug_assert_eq",
    "debug_assert_ne",
    "eprint",
    "eprintln",
    "format",
    "format_args",
    "format_args_nl",
    "panic",
    "print",
    "println",
    "todo",
    "unimplemented",
    "unreachable",
    "write",
    "writeln",
];

/// Visits every expression a known macro's arguments contain.
pub(super) fn for_each_argument(mac: &syn::Macro, mut visit: impl FnMut(&Expr)) {
    let Some(name) = mac
        .path
        .segments
        .last()
        .map(|segment| segment.ident.to_string())
    else {
        return;
    };
    let tokens = mac.tokens.clone();
    match name.as_str() {
        "json" => {
            // A malformed body yields what was read before the error.
            let _ = (|input: ParseStream<'_>| json_value(input, &mut visit)).parse2(tokens);
        }
        // `vec![a, b]` and `vec![item; count]` are exactly an array
        // expression's contents.
        "vec" => {
            let array = TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::Bracket,
                tokens,
            ));
            if let Ok(array) = syn::parse2::<Expr>(TokenStream::from(array)) {
                visit(&array);
            }
        }
        name if EXPRESSION_LISTS.contains(&name) => {
            let Ok(arguments) = Punctuated::<Expr, Token![,]>::parse_terminated.parse2(tokens)
            else {
                return;
            };
            for argument in &arguments {
                visit(argument);
            }
        }
        _ => {}
    }
}

/// One JSON value: a `{..}` object, a `[..]` array, or a Rust expression
/// (`null` included, which names nothing).
fn json_value(input: ParseStream<'_>, visit: &mut dyn FnMut(&Expr)) -> syn::Result<()> {
    if input.peek(token::Brace) && group_ends_value(input) {
        let content;
        syn::braced!(content in input);
        return json_list(&content, visit, json_member);
    }
    if input.peek(token::Bracket) && group_ends_value(input) {
        let content;
        syn::bracketed!(content in input);
        return json_list(&content, visit, json_value);
    }
    visit(&input.parse::<Expr>()?);
    Ok(())
}

/// `"key": value` or `(key_expression): value`.
fn json_member(input: ParseStream<'_>, visit: &mut dyn FnMut(&Expr)) -> syn::Result<()> {
    visit(&input.parse::<Expr>()?);
    input.parse::<Token![:]>()?;
    json_value(input, visit)
}

/// Reads one entry of a JSON object or array.
type Entry = fn(ParseStream<'_>, &mut dyn FnMut(&Expr)) -> syn::Result<()>;

fn json_list(
    input: ParseStream<'_>,
    visit: &mut dyn FnMut(&Expr),
    entry: Entry,
) -> syn::Result<()> {
    while !input.is_empty() {
        entry(input, visit)?;
        if !input.is_empty() {
            input.parse::<Token![,]>()?;
        }
    }
    Ok(())
}

/// A bracketed or braced group is a JSON array or object only when it is the
/// whole value; `[a, b].len()` is a Rust expression.
fn group_ends_value(input: ParseStream<'_>) -> bool {
    let fork = input.fork();
    fork.parse::<TokenTree>().is_ok() && (fork.is_empty() || fork.peek(Token![,]))
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use weavatrix_graph::EdgeKind;

    fn calls(text: &str) -> Vec<(String, String, u32)> {
        let facts = RustAdapter
            .parse(SourceFile {
                path: "src/lib.rs",
                text,
            })
            .unwrap();
        facts
            .references
            .iter()
            .filter(|item| item.kind == EdgeKind::Calls)
            .map(|item| {
                let owner = item.owner.as_ref().map(|owner| owner.name.clone());
                (
                    item.name.clone(),
                    owner.unwrap_or_default(),
                    item.span.start.line,
                )
            })
            .collect()
    }

    #[test]
    fn extracts_calls_inside_standard_formatting_macros() {
        let found = calls(
            r#"
fn resolve_target(selector: &str) -> String { selector.to_owned() }
fn resolve_target_path(selector: &str) -> String {
    format!("/{}", resolve_target(selector))
}
"#,
        );
        assert!(found.contains(&("resolve_target".into(), "resolve_target_path".into(), 4)));
    }

    #[test]
    fn does_not_guess_that_arbitrary_macro_tokens_are_calls() {
        let found = calls(
            r"
fn resolve_target(selector: &str) -> String { selector.to_owned() }
fn declaration_dsl() {
    unknown_dsl!(resolve_target(selector));
}
",
        );
        assert!(found.iter().all(|(name, _, _)| name != "resolve_target"));
    }

    #[test]
    fn reads_values_and_keys_of_nested_json_objects_and_arrays() {
        let found = calls(
            r#"
fn report(state: &State) -> Value {
    Ok(json!({
        "reason": stop_reason(state),
        "nested": {"items": [first(), {"deep": second()}], "none": null},
        (key()): [third(), [fourth()]],
        "chained": [a, b].len(),
    }))
}
"#,
        );
        for (name, line) in [
            ("stop_reason", 4),
            ("first", 5),
            ("second", 5),
            ("key", 6),
            ("third", 6),
            ("fourth", 6),
            ("len", 7),
        ] {
            assert!(
                found.contains(&(name.into(), "report".into(), line)),
                "{name} at line {line} in {found:?}"
            );
        }
    }

    #[test]
    fn reads_assertion_and_vec_arguments() {
        let found = calls(
            r#"
fn check() {
    assert_eq!(similarity(1), 2, "message {}", describe());
    assert!(valid(3));
    let items = vec![make(1), make(2)];
    let filled = vec![zero(); 4];
}
"#,
        );
        for name in ["similarity", "describe", "valid", "make", "zero"] {
            assert!(
                found
                    .iter()
                    .any(|(found, owner, _)| found == name && owner == "check"),
                "{name} in {found:?}"
            );
        }
    }
}
