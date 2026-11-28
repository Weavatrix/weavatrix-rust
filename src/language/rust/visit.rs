//! The syntax walk: declarations, imports, calls, and the scopes method
//! receivers are read in.

use super::syntax::{impl_owner, source_span, use_binding, use_tree_targets};
use super::{Collector, ImportFact, OwnerUpdate, is_public, macro_calls};
use syn::spanned::Spanned;
use syn::visit::Visit;
use weavatrix_graph::{EdgeKind, NodeKind};

impl<'ast> Visit<'ast> for Collector<'_> {
    fn visit_item_fn(&mut self, node: &'ast syn::ItemFn) {
        self.with_test_context(&node.attrs, |collector| {
            let owner = collector.add_symbol(
                &node.sig.ident,
                NodeKind::Function,
                node.span(),
                is_public(&node.vis),
            );
            collector.with_owner(OwnerUpdate::Symbol(owner), |collector| {
                collector.add_attribute_endpoints(&node.attrs);
                syn::visit::visit_item_fn(collector, node);
            });
        });
    }

    fn visit_impl_item_fn(&mut self, node: &'ast syn::ImplItemFn) {
        self.with_test_context(&node.attrs, |collector| {
            let type_name = collector.owner.type_name.clone();
            let owner = collector.add_symbol(
                &node.sig.ident,
                NodeKind::Method,
                node.span(),
                is_public(&node.vis),
            );
            collector.with_owner(OwnerUpdate::Symbol(owner), |collector| {
                if let Some(type_name) = type_name {
                    collector.add_reference(
                        type_name,
                        EdgeKind::References,
                        false,
                        node.sig.ident.span(),
                    );
                }
                collector.add_attribute_endpoints(&node.attrs);
                syn::visit::visit_impl_item_fn(collector, node);
            });
        });
    }

    fn visit_trait_item_fn(&mut self, node: &'ast syn::TraitItemFn) {
        self.with_test_context(&node.attrs, |collector| {
            let owner = collector.add_symbol(&node.sig.ident, NodeKind::Method, node.span(), false);
            collector.with_owner(OwnerUpdate::Symbol(owner), |collector| {
                syn::visit::visit_trait_item_fn(collector, node);
            });
        });
    }

    fn visit_item_struct(&mut self, node: &'ast syn::ItemStruct) {
        self.with_test_context(&node.attrs, |collector| {
            collector.add_symbol(
                &node.ident,
                NodeKind::Struct,
                node.span(),
                is_public(&node.vis),
            );
            syn::visit::visit_item_struct(collector, node);
        });
    }

    fn visit_item_enum(&mut self, node: &'ast syn::ItemEnum) {
        self.with_test_context(&node.attrs, |collector| {
            collector.add_symbol(
                &node.ident,
                NodeKind::Enum,
                node.span(),
                is_public(&node.vis),
            );
            syn::visit::visit_item_enum(collector, node);
        });
    }

    fn visit_item_trait(&mut self, node: &'ast syn::ItemTrait) {
        self.with_test_context(&node.attrs, |collector| {
            collector.add_symbol(
                &node.ident,
                NodeKind::Trait,
                node.span(),
                is_public(&node.vis),
            );
            collector.with_owner(OwnerUpdate::Type(node.ident.to_string()), |collector| {
                syn::visit::visit_item_trait(collector, node);
            });
        });
    }

    fn visit_item_impl(&mut self, node: &'ast syn::ItemImpl) {
        self.with_test_context(&node.attrs, |collector| {
            collector.collect_trait_implementation(node);
            if let Some(owner) = impl_owner(&node.self_ty) {
                collector.with_owner(OwnerUpdate::Type(owner), |collector| {
                    syn::visit::visit_item_impl(collector, node);
                });
            } else {
                syn::visit::visit_item_impl(collector, node);
            }
        });
    }

    fn visit_item_type(&mut self, node: &'ast syn::ItemType) {
        self.with_test_context(&node.attrs, |collector| {
            collector.add_symbol(
                &node.ident,
                NodeKind::TypeAlias,
                node.span(),
                is_public(&node.vis),
            );
            syn::visit::visit_item_type(collector, node);
        });
    }

    fn visit_item_const(&mut self, node: &'ast syn::ItemConst) {
        self.with_test_context(&node.attrs, |collector| {
            collector.add_symbol(
                &node.ident,
                NodeKind::Constant,
                node.span(),
                is_public(&node.vis),
            );
            syn::visit::visit_item_const(collector, node);
        });
    }

    fn visit_item_static(&mut self, node: &'ast syn::ItemStatic) {
        self.with_test_context(&node.attrs, |collector| {
            collector.add_symbol(
                &node.ident,
                NodeKind::Static,
                node.span(),
                is_public(&node.vis),
            );
            syn::visit::visit_item_static(collector, node);
        });
    }

    fn visit_item_mod(&mut self, node: &'ast syn::ItemMod) {
        self.with_test_context(&node.attrs, |collector| {
            collector.add_symbol(
                &node.ident,
                NodeKind::Module,
                node.span(),
                is_public(&node.vis),
            );
            if node.content.is_some() {
                collector.module_scope.enter(node);
            } else {
                // `mod x;` pulls in x.rs or x/mod.rs; keep those files reachable.
                let target = collector.module_scope.declared_target(node);
                collector.facts.imports.push(ImportFact::new(
                    target,
                    source_span(collector.path, node.span()),
                ));
            }
            syn::visit::visit_item_mod(collector, node);
            if node.content.is_some() {
                collector.module_scope.leave();
            }
        });
    }

    fn visit_item_use(&mut self, node: &'ast syn::ItemUse) {
        for target in use_tree_targets(&node.tree) {
            let binding = use_binding(&target);
            let target = self.module_scope.target(&target);
            let fact = ImportFact::new(target, source_span(self.path, node.span()))
                .with_bindings(binding.into_iter().collect());
            if matches!(node.vis, syn::Visibility::Inherited) {
                self.facts.imports.push(fact);
            } else {
                self.facts.reexports.push(fact);
            }
        }
        syn::visit::visit_item_use(self, node);
    }

    fn visit_expr_call(&mut self, node: &'ast syn::ExprCall) {
        self.collect_call(node);
        syn::visit::visit_expr_call(self, node);
    }

    fn visit_expr_method_call(&mut self, node: &'ast syn::ExprMethodCall) {
        self.collect_method_call(node);
        syn::visit::visit_expr_method_call(self, node);
    }

    fn visit_expr_macro(&mut self, node: &'ast syn::ExprMacro) {
        macro_calls::for_each_argument(&node.mac, |argument| self.visit_expr(argument));
        syn::visit::visit_expr_macro(self, node);
    }

    fn visit_stmt_macro(&mut self, node: &'ast syn::StmtMacro) {
        macro_calls::for_each_argument(&node.mac, |argument| self.visit_expr(argument));
        syn::visit::visit_stmt_macro(self, node);
    }

    fn visit_macro(&mut self, node: &'ast syn::Macro) {
        self.collect_embedded_file(node);
        syn::visit::visit_macro(self, node);
    }

    fn visit_type_path(&mut self, node: &'ast syn::TypePath) {
        // Never bind a qualified path by its final segment alone.
        if node.qself.is_none()
            && node.path.segments.len() == 1
            && let Some(segment) = node.path.segments.last()
        {
            self.add_reference(
                segment.ident.to_string(),
                EdgeKind::References,
                false,
                node.span(),
            );
        }
        syn::visit::visit_type_path(self, node);
    }

    // Scopes and bindings, so a method receiver can be read against the
    // type its declaration writes. A `let` binds after its initializer, and
    // `if let` after its scrutinee: `let state = state.snapshot();` still
    // calls through the outer `state`.

    fn visit_block(&mut self, node: &'ast syn::Block) {
        self.in_scope(|collector| syn::visit::visit_block(collector, node));
    }

    fn visit_expr_closure(&mut self, node: &'ast syn::ExprClosure) {
        self.in_scope(|collector| syn::visit::visit_expr_closure(collector, node));
    }

    fn visit_arm(&mut self, node: &'ast syn::Arm) {
        self.in_scope(|collector| syn::visit::visit_arm(collector, node));
    }

    fn visit_expr_if(&mut self, node: &'ast syn::ExprIf) {
        self.in_scope(|collector| syn::visit::visit_expr_if(collector, node));
    }

    fn visit_expr_while(&mut self, node: &'ast syn::ExprWhile) {
        self.in_scope(|collector| syn::visit::visit_expr_while(collector, node));
    }

    fn visit_expr_for_loop(&mut self, node: &'ast syn::ExprForLoop) {
        self.visit_expr(&node.expr);
        self.in_scope(|collector| {
            collector.visit_pat(&node.pat);
            collector.bind_iterated(&node.pat, &node.expr);
            collector.visit_block(&node.body);
        });
    }

    fn visit_local(&mut self, node: &'ast syn::Local) {
        if let Some(init) = &node.init {
            self.visit_local_init(init);
        }
        self.visit_pat(&node.pat);
        if let Some(init) = &node.init {
            self.bind_method_result(&node.pat, &init.expr);
        }
    }

    fn visit_expr_let(&mut self, node: &'ast syn::ExprLet) {
        self.visit_expr(&node.expr);
        self.visit_pat(&node.pat);
    }

    fn visit_pat_ident(&mut self, node: &'ast syn::PatIdent) {
        self.bind_pattern(node);
        syn::visit::visit_pat_ident(self, node);
    }

    fn visit_pat_type(&mut self, node: &'ast syn::PatType) {
        syn::visit::visit_pat_type(self, node);
        self.bind_typed_pattern(node);
    }
}
