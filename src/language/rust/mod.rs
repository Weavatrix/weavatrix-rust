use super::{
    DomainFact, FileFacts, ImportFact, Language, LanguageAdapter, ReferenceFact, SourceFile,
    SymbolFact, SymbolLocator,
};
use crate::model::{Diagnostic, Result};
use syn::visit::Visit;

use endpoints::{
    associated_owner_name, attribute_routes, bare_path_name, callable_name, path_qualifier,
    route_call,
};
use module_scope::{ModuleScope, OwnerScope, OwnerUpdate, sort_facts};
use syntax::{attributes_mark_test, source_span};

mod collector;
mod endpoints;
mod macro_calls;
mod module_scope;
mod receivers;
mod syntax;
mod variants;
mod visit;

#[derive(Debug, Clone, Copy)]
pub struct RustAdapter;

impl LanguageAdapter for RustAdapter {
    fn language(&self) -> Language {
        Language::Rust
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["rs"]
    }

    fn extractor(&self) -> &'static str {
        "weavatrix.rust.syn"
    }

    fn parse(&self, source: SourceFile<'_>) -> Result<FileFacts> {
        let syntax = match syn::parse_file(source.text) {
            Ok(syntax) => syntax,
            Err(error) => {
                return Ok(FileFacts {
                    diagnostics: vec![Diagnostic {
                        code: "rust.syntax_error".into(),
                        message: error.to_string(),
                        span: Some(source_span(source.path, error.span())),
                    }],
                    ..FileFacts::default()
                });
            }
        };

        let mut collector = Collector {
            path: source.path,
            facts: FileFacts::default(),
            owner: OwnerScope::default(),
            test_context: false,
            module_scope: ModuleScope::for_file(&syntax),
            locals: receivers::Locals::default(),
        };
        collector.visit_file(&syntax);
        sort_facts(&mut collector.facts);
        collector.facts.variants = variants::conditional_variants(source.path, &syntax);
        if let Some(regs) = super::agent::analyze_rust(source.path, source.text) {
            collector.facts.symbols.extend(regs.symbols);
            collector.facts.domains.extend(regs.domains);
            collector.facts.diagnostics.extend(regs.diagnostics);
        }
        super::frameworks::augment_source(&mut collector.facts, source.path, source.text);
        Ok(collector.facts)
    }
}

struct Collector<'source> {
    path: &'source str,
    facts: FileFacts,
    owner: OwnerScope,
    test_context: bool,
    module_scope: ModuleScope,
    /// The locals of the function being visited, for method receivers.
    locals: receivers::Locals,
}

fn is_public(visibility: &syn::Visibility) -> bool {
    matches!(visibility, syn::Visibility::Public(_))
}

#[cfg(test)]
mod tests;
