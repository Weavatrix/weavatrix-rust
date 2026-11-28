//! What a source file says it loads: module imports, re-exports, and files
//! compiled into it.

use weavatrix_graph::SourceSpan;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportBindingFact {
    /// The name exported by the imported module.
    pub imported: String,
    /// The name made available in the importing file.
    pub local: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportFact {
    pub target: String,
    pub span: SourceSpan,
    /// A type-position import (`import type { X } from ...`). It disappears at
    /// compile time, so it couples declarations without coupling runtime
    /// behaviour, and architecture rules distinguish the two.
    pub type_only: bool,
    /// Exact exported-to-local bindings, when the parser can prove them.
    pub bindings: Vec<ImportBindingFact>,
    /// The target's content is compiled into this file (`include_str!`,
    /// `include_bytes!`, `include!`), so the file is used without being a
    /// module this one imports names from.
    pub embedded: bool,
}

impl ImportFact {
    #[must_use]
    pub fn new(target: String, span: SourceSpan) -> Self {
        Self {
            target,
            span,
            type_only: false,
            bindings: Vec::new(),
            embedded: false,
        }
    }

    #[must_use]
    pub fn type_only(target: String, span: SourceSpan) -> Self {
        Self {
            type_only: true,
            ..Self::new(target, span)
        }
    }

    /// A file whose content is compiled into the importing one.
    #[must_use]
    pub fn embedded(target: String, span: SourceSpan) -> Self {
        Self {
            embedded: true,
            ..Self::new(target, span)
        }
    }

    #[must_use]
    pub fn with_bindings(mut self, bindings: Vec<ImportBindingFact>) -> Self {
        self.bindings = bindings;
        self
    }
}
