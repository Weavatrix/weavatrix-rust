use super::AnalysisState;
use crate::analyzer::imports::{ImportSources, resolve as resolve_imports};
use crate::analyzer::references::{Scope, resolve as resolve_references, resolve_route_handlers};
use crate::analyzer::support::{locator_key, parsed_provenance};
use crate::language::{Language, SymbolLocator};
use crate::model::Result;
use std::collections::BTreeMap;
use weavatrix_graph::{Edge, EdgeKind, NodeId, NodeKind};

impl AnalysisState {
    /// Keeps only the first of several `#[cfg]` variants of one item in the
    /// symbol tables, so a name resolves to it instead of being ambiguous,
    /// and remembers the others so the reference reaches every variant.
    pub(in crate::analyzer) fn add_variants(
        &mut self,
        relative: &str,
        language: &Language,
        groups: Vec<Vec<SymbolLocator>>,
        local: &BTreeMap<(NodeKind, String, u32, u32), NodeId>,
    ) {
        for group in groups {
            let ids = group
                .iter()
                .filter_map(|variant| {
                    local
                        .get(&locator_key(&variant.kind, &variant.name, &variant.span))
                        .cloned()
                })
                .collect::<Vec<_>>();
            let ([first, ..], Some(variant)) = (ids.as_slice(), group.first()) else {
                continue;
            };
            if ids.len() < 2 {
                continue;
            }
            let later = |id: &NodeId| ids[1..].contains(id);
            if let Some(named) = self
                .symbol_index
                .get_mut(language)
                .and_then(|names| names.get_mut(&variant.name))
            {
                named.retain(|id| !later(id));
            }
            if let Some(named) = self
                .scoped_symbols
                .get_mut(relative)
                .and_then(|names| names.get_mut(&variant.name))
            {
                named.retain(|id| !later(id));
            }
            self.variants.insert(first.clone(), ids.clone());
        }
    }

    pub(in crate::analyzer) fn resolve_references(&mut self) -> Result<()> {
        let sources = ImportSources {
            files: &self.file_index,
            symbols: &self.scoped_symbols,
            repository_label: &self.repository_label,
            root: &self.root,
        };
        let (scopes, unresolved) = resolve_imports(
            &mut self.graph,
            &sources,
            std::mem::take(&mut self.pending_imports),
            std::mem::take(&mut self.pending_reexports),
        )?;
        self.diagnostics.extend(unresolved);
        // Every file has been read, so a type declared in one file can claim
        // members another file wrote for it. Ambiguity remains unresolved.
        for (language, owner, member, span, extractor) in std::mem::take(&mut self.pending_methods)
        {
            let Some(candidates) = self
                .symbol_index
                .get(&language)
                .and_then(|names| names.get(&owner))
            else {
                continue;
            };
            if let [only] = candidates.as_slice()
                && *only != member
            {
                self.graph.add_edge(Edge::new(
                    only.clone(),
                    member,
                    EdgeKind::Method,
                    parsed_provenance(extractor, Some(span))?,
                ))?;
            }
        }
        let scope = Scope {
            symbols: &self.symbol_index,
            per_file: &self.scoped_symbols,
            owners: &self.symbol_owners,
            imports: &scopes,
            variants: &self.variants,
        };
        resolve_references(
            &mut self.graph,
            &scope,
            std::mem::take(&mut self.pending_references),
        )?;
        resolve_route_handlers(
            &mut self.graph,
            &scope,
            &self.script_default_members,
            std::mem::take(&mut self.pending_route_handlers),
        )?;
        self.resolve_web3_bindings()
    }
}
