//! What the source writes down about a method call's receiver.
//!
//! `state.snapshot()` names `RepositoryState::snapshot` only when `state` was
//! declared `state: &RepositoryState`. The analyzer cannot see declarations
//! of locals, so every method call carries its receiver in one of these
//! spellings, which `analyzer::references::rust::receivers` reads back:
//!
//! - `self`: the type the enclosing impl or trait implements;
//! - `name: Type`: a parameter or `let` whose declared type is the path
//!   `Type`, with references, parentheses and generic arguments dropped, or
//!   the binding of `for name in [a, b]` over locals of that one type;
//! - `name: _`: a declared type that is not such a path (a slice, a tuple,
//!   `impl Trait`, `dyn Trait`, a `::`-rooted path);
//! - `name: m()`: a `let` or `for` binding of what the method call `m`
//!   returned, whose type the source does not write;
//! - `m()`: the value the method call `m` returned (`state.graph().node(..)`
//!   has the receiver `graph()`), with `?` and parentheses looked through;
//! - `name`: any other value whose type the source does not write;
//! - `_`: any other expression, such as `self.state` or `Type::new(..)`.
//!
//! A method's result is most often a type of another crate (`graph()`
//! returning a `weavatrix_graph::Graph`), so the analyzer never binds a call
//! on it by name alone. A binding is visible from its pattern to the end of
//! its block, closure, match arm, `if`, `while` or `for`. An untyped binding
//! still shadows an outer typed one, so `let state = state.snapshot();` never
//! lets the later `state` borrow the parameter's type.

use super::Collector;
use super::endpoints::bare_path_name;
use std::collections::HashMap;

/// Locals visible at one point of a function body, innermost frame last.
/// `Some` holds what follows `name: ` in the receiver spelling (a type path,
/// `_` or `m()`); `None` is a binding whose type the source does not write.
#[derive(Default)]
pub(super) struct Locals {
    frames: Vec<HashMap<String, Option<String>>>,
}

impl Locals {
    /// The spelling recorded for a method call on this receiver.
    pub(super) fn receiver(&self, expression: &syn::Expr) -> String {
        let Some(name) = bare_path_name(expression) else {
            return method_result(expression).unwrap_or_else(|| "_".to_owned());
        };
        if name == "self" {
            return name;
        }
        match self.lookup(&name) {
            Some(Some(declared)) => format!("{name}: {declared}"),
            _ => name,
        }
    }

    /// Whether a pattern in scope binds this name. A local shadows every item
    /// of the same name, so `set.insert(key)` passes the local `key`.
    pub(super) fn binds(&self, name: &str) -> bool {
        self.lookup(name).is_some()
    }

    /// The innermost binding of a name, if a pattern bound it.
    fn lookup(&self, name: &str) -> Option<&Option<String>> {
        self.frames.iter().rev().find_map(|frame| frame.get(name))
    }

    fn bind(&mut self, name: String, declared: Option<String>) {
        if let Some(frame) = self.frames.last_mut() {
            frame.insert(name, declared);
        }
    }
}

/// `m()` when the expression is what the method call `m` returned.
fn method_result(mut expression: &syn::Expr) -> Option<String> {
    loop {
        expression = match expression {
            syn::Expr::Paren(parenthesized) => &parenthesized.expr,
            syn::Expr::Group(group) => &group.expr,
            syn::Expr::Try(attempt) => &attempt.expr,
            syn::Expr::MethodCall(call) => return Some(format!("{}()", call.method)),
            _ => return None,
        };
    }
}

/// The type path a declaration writes, as the receiver spelling records it.
fn declared_type(ty: &syn::Type) -> String {
    match ty {
        syn::Type::Reference(reference) => declared_type(&reference.elem),
        syn::Type::Paren(parenthesized) => declared_type(&parenthesized.elem),
        syn::Type::Group(group) => declared_type(&group.elem),
        syn::Type::Path(path) if path.qself.is_none() && path.path.leading_colon.is_none() => path
            .path
            .segments
            .iter()
            .map(|segment| segment.ident.to_string())
            .collect::<Vec<_>>()
            .join("::"),
        _ => "_".to_owned(),
    }
}

impl Collector<'_> {
    /// Runs `visit` in a scope whose bindings end with it.
    pub(super) fn in_scope(&mut self, visit: impl FnOnce(&mut Self)) {
        self.locals.frames.push(HashMap::new());
        visit(self);
        self.locals.frames.pop();
    }

    /// Runs `visit` with no locals of the enclosing function: a nested `fn`
    /// cannot see them.
    pub(super) fn in_function(&mut self, visit: impl FnOnce(&mut Self)) {
        let outer = std::mem::take(&mut self.locals);
        self.in_scope(visit);
        self.locals = outer;
    }

    /// `name` or `mut name` in any pattern: a binding of unwritten type.
    pub(super) fn bind_pattern(&mut self, node: &syn::PatIdent) {
        self.locals.bind(node.ident.to_string(), None);
    }

    /// `for name in [a, b]` with `a` and `b` locals of one declared type:
    /// `name` has that type. `for name in x.m()` is what a method returned.
    pub(super) fn bind_iterated(&mut self, pattern: &syn::Pat, values: &syn::Expr) {
        let mut values = values;
        while let syn::Expr::Reference(reference) = values {
            values = &reference.expr;
        }
        let declared = match values {
            syn::Expr::Array(array) => array
                .elems
                .iter()
                .map(|element| {
                    let name = bare_path_name(element)?;
                    let declared = self.locals.lookup(&name)?.as_deref()?;
                    (declared != "_" && !declared.ends_with("()")).then(|| declared.to_owned())
                })
                .reduce(|left, right| left.filter(|left| Some(left) == right.as_ref()))
                .flatten(),
            _ => None,
        };
        match (pattern, declared) {
            (syn::Pat::Ident(ident), Some(declared)) if ident.subpat.is_none() => {
                self.locals.bind(ident.ident.to_string(), Some(declared));
            }
            _ => self.bind_method_result(pattern, values),
        }
    }

    /// `let name = x.m();` or `for name in x.m()`: a value derived from what
    /// a method returned. Called after the pattern itself was bound.
    pub(super) fn bind_method_result(&mut self, pattern: &syn::Pat, value: &syn::Expr) {
        if let syn::Pat::Ident(ident) = pattern
            && ident.subpat.is_none()
            && let Some(result) = method_result(value)
        {
            self.locals.bind(ident.ident.to_string(), Some(result));
        }
    }

    /// `name: Type` in a parameter, a closure parameter or a `let`.
    pub(super) fn bind_typed_pattern(&mut self, node: &syn::PatType) {
        if let syn::Pat::Ident(ident) = &*node.pat
            && ident.subpat.is_none()
        {
            self.locals
                .bind(ident.ident.to_string(), Some(declared_type(&node.ty)));
        }
    }
}
