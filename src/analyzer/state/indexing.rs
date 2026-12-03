use super::{AnalysisState, ParseOutcome, ParsedSource};
use crate::analyzer::imports::PendingImport;
use crate::analyzer::references::PendingReference;
use crate::analyzer::support::{locator_key, parsed_provenance, symbol_id};
use crate::language::{FileFacts, ImportFact, Language, ReferenceFact, SymbolFact};
use crate::model::{Diagnostic, Result};
use std::collections::BTreeMap;
use weavatrix_graph::{Edge, EdgeKind, Node, NodeId, NodeKind};

impl AnalysisState {
    pub(in crate::analyzer) fn integrate(&mut self, parsed: ParsedSource) -> Result<()> {
        let ParsedSource {
            relative,
            bytes,
            content_hash,
            transport_candidate,
            outcome,
        } = parsed;
        let (language, extractor, facts) = match outcome {
            ParseOutcome::Skipped => return Ok(()),
            ParseOutcome::NonUtf8 => {
                self.diagnostics.push(Diagnostic {
                    code: "scan.non_utf8".into(),
                    message: format!("skipped non-UTF-8 source file {relative}"),
                    span: None,
                });
                return Ok(());
            }
            ParseOutcome::Parsed {
                language,
                extractor,
                facts,
            } => (language, extractor, facts),
        };
        let file_id = self.add_file_node(
            &relative,
            bytes,
            content_hash.as_deref(),
            &language,
            transport_candidate,
        )?;
        let FileFacts {
            symbols,
            references,
            imports,
            domains,
            bound_edges,
            diagnostics,
            mounts: _,
            reexports,
            variants,
            route_handlers,
            script_default_members,
        } = *facts;
        if !script_default_members.is_empty() {
            self.script_default_members
                .insert(relative.clone(), script_default_members);
        }
        self.diagnostics.extend(diagnostics);
        let local_symbols = self.add_symbols(&relative, &file_id, &language, extractor, symbols)?;
        self.add_variants(&relative, &language, variants, &local_symbols);
        self.add_imports(&relative, &file_id, &language, extractor, imports);
        for reexport in reexports {
            self.pending_reexports.push(PendingImport {
                source: file_id.clone(),
                source_path: relative.clone(),
                language: language.clone(),
                extractor,
                import: reexport,
            });
        }
        self.add_domains(&file_id, extractor, domains, route_handlers, &local_symbols)?;
        self.add_bound_edges(extractor, bound_edges, &local_symbols)?;
        self.collect_references(
            &relative,
            &file_id,
            &language,
            extractor,
            references,
            &local_symbols,
        );
        Ok(())
    }

    fn add_file_node(
        &mut self,
        relative: &str,
        bytes: u64,
        content_hash: Option<&str>,
        language: &Language,
        transport_candidate: bool,
    ) -> Result<NodeId> {
        let file_node = Node::new(format!("file:{relative}"), relative, NodeKind::File)?
            .with_language(language.as_str())
            .with_attribute("bytes", bytes)
            .with_attribute("transport_candidate", transport_candidate);
        let file_node = match content_hash {
            Some(hash) => file_node.with_attribute("content_hash", hash),
            None => file_node,
        };
        let file_id = file_node.id.clone();
        self.graph.add_node(file_node)?;
        self.file_index.insert(relative.to_owned(), file_id.clone());
        self.graph.add_edge(Edge::new(
            self.repository_id.clone(),
            file_id.clone(),
            EdgeKind::Contains,
            parsed_provenance("weavatrix.scan", None)?,
        ))?;
        Ok(file_id)
    }

    fn add_symbols(
        &mut self,
        relative: &str,
        file_id: &NodeId,
        language: &Language,
        extractor: &'static str,
        symbols: Vec<SymbolFact>,
    ) -> Result<BTreeMap<(NodeKind, String, u32, u32), NodeId>> {
        let mut owners: BTreeMap<String, NodeId> = BTreeMap::new();
        let mut local = BTreeMap::new();
        for symbol in symbols {
            let declaration_span = symbol
                .source_extent
                .clone()
                .unwrap_or_else(|| symbol.span.clone());
            let mut node = Node::new(
                symbol_id(relative, &symbol),
                symbol.name.clone(),
                symbol.kind.clone(),
            )?
            .with_language(language.as_str())
            .with_span(declaration_span);
            if symbol.test_only {
                node = node.with_attribute("test_only", true);
            }
            if symbol.exported {
                node = node.with_attribute("exported", true);
            }
            if let Some(fingerprint) = &symbol.source_fingerprint {
                node = node.with_attribute("source_fingerprint", fingerprint.clone());
            }
            let id = node.id.clone();
            self.register_web3_symbol(relative, &symbol.kind, &symbol.name, &id);
            if let Some(owner) = &symbol.owner {
                self.symbol_owners.insert(id.clone(), owner.clone());
            }
            local.insert(
                locator_key(&symbol.kind, &symbol.name, &symbol.span),
                id.clone(),
            );
            self.symbol_index
                .entry(language.clone())
                .or_default()
                .entry(symbol.name.clone())
                .or_default()
                .push(id.clone());
            self.scoped_symbols
                .entry(relative.to_owned())
                .or_default()
                .entry(symbol.name.clone())
                .or_default()
                .push(id.clone());
            self.graph.add_node(node)?;
            if symbol.kind == NodeKind::Method
                && let Some(name) = symbol.owner.as_ref()
            {
                match owners.get(name) {
                    Some(owner) if *owner != id => {
                        self.graph.add_edge(Edge::new(
                            owner.clone(),
                            id.clone(),
                            EdgeKind::Method,
                            parsed_provenance(extractor, Some(symbol.span.clone()))?,
                        ))?;
                    }
                    None => self.pending_methods.push((
                        language.clone(),
                        name.clone(),
                        id.clone(),
                        symbol.span.clone(),
                        extractor,
                    )),
                    Some(_) => {}
                }
            }
            owners.entry(symbol.name.clone()).or_insert(id.clone());
            self.graph.add_edge(Edge::new(
                file_id.clone(),
                id,
                EdgeKind::Contains,
                parsed_provenance(extractor, Some(symbol.span))?,
            ))?;
        }
        Ok(local)
    }

    fn add_imports(
        &mut self,
        relative: &str,
        file_id: &NodeId,
        language: &Language,
        extractor: &'static str,
        imports: Vec<ImportFact>,
    ) {
        for import in imports {
            self.pending_imports.push(PendingImport {
                source: file_id.clone(),
                source_path: relative.to_owned(),
                language: language.clone(),
                extractor,
                import,
            });
        }
    }

    fn collect_references(
        &mut self,
        relative: &str,
        file_id: &NodeId,
        language: &Language,
        extractor: &'static str,
        references: Vec<ReferenceFact>,
        local_symbols: &BTreeMap<(NodeKind, String, u32, u32), NodeId>,
    ) {
        for reference in references {
            let source = reference
                .owner
                .as_ref()
                .and_then(|owner| {
                    local_symbols
                        .get(&locator_key(&owner.kind, &owner.name, &owner.span))
                        .cloned()
                })
                .unwrap_or_else(|| file_id.clone());
            self.pending_references.push(PendingReference {
                source,
                source_path: relative.to_owned(),
                language: language.clone(),
                extractor,
                reference,
            });
        }
    }
}
