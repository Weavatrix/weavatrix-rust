//! Import facts and deterministic cross-file resolution.

mod barrels;
mod candidates;
mod configuration;
mod languages;
mod native;
mod paths;
mod resolution;
mod scopes;
mod specifiers;
mod swift;

use super::support::{parsed_provenance, sanitize_id};
use crate::language::{ImportFact, Language};
use crate::model::{Diagnostic, Result};
use barrels::Barrels;
use paths::package_name;
use resolution::ResolutionContext;
pub(super) use scopes::{GoPackage, ImportScopes, ImportedBinding, RustScopes, RustUse};
use specifiers::{SpecifierClass, classify_specifier};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use weavatrix_graph::{Edge, EdgeKind, GraphBuilder, Node, NodeId, NodeKind};

pub(super) struct PendingImport {
    pub source: NodeId,
    pub source_path: String,
    pub language: Language,
    pub extractor: &'static str,
    pub import: ImportFact,
}

/// What import resolution reads besides the imports themselves.
pub(super) struct ImportSources<'a> {
    pub files: &'a BTreeMap<String, NodeId>,
    /// Per-file symbol tables; a Rust `mod` item is recognized by its symbol.
    pub symbols: &'a HashMap<String, HashMap<String, Vec<NodeId>>>,
    pub repository_label: &'a str,
    pub root: &'a Path,
}

pub(super) fn resolve(
    graph: &mut GraphBuilder,
    sources: &ImportSources<'_>,
    imports: Vec<PendingImport>,
    reexports: Vec<PendingImport>,
) -> Result<(ImportScopes, Vec<Diagnostic>)> {
    let files = sources.files;
    let context = ResolutionContext::new(sources, &imports);
    let native_items = imports.iter().chain(&reexports).collect::<Vec<_>>();
    let rust = native::rust_scopes(&context, files, sources.symbols, &native_items);
    let go = native::go_scopes(&context, files, &native_items);
    let mut forwards = Barrels::new(sources.symbols);
    resolve_reexports(graph, files, &context, reexports, &mut forwards)?;
    let (mut scopes, diagnostics) = resolve_imports(graph, files, &context, imports, &forwards)?;
    scopes.rust = rust;
    scopes.go = go;
    swift::add_module_scopes(&mut scopes, files);
    Ok((scopes, diagnostics))
}

/// Records re-export evidence and fills the barrel map: a file that
/// forwards another module's surface, so importers of the barrel reach the
/// modules that define the names they import.
fn resolve_reexports(
    graph: &mut GraphBuilder,
    files: &BTreeMap<String, NodeId>,
    context: &ResolutionContext<'_>,
    reexports: Vec<PendingImport>,
    forwards: &mut Barrels<'_>,
) -> Result<()> {
    for item in reexports {
        let Some(target) = context.local_path(&item) else {
            continue;
        };
        if target == item.source_path {
            continue;
        }
        forwards.add(&item.source_path, &target, &item.import.bindings);
        if let Some(target_id) = files.get(&target) {
            let provenance = parsed_provenance(item.extractor, Some(item.import.span.clone()))?
                .with_detail(format!("re-export; specifier: {}", item.import.target));
            graph.add_edge(Edge::new(
                item.source.clone(),
                target_id.clone(),
                EdgeKind::ReExports,
                provenance,
            ))?;
        }
    }
    Ok(())
}

fn resolve_imports(
    graph: &mut GraphBuilder,
    files: &BTreeMap<String, NodeId>,
    context: &ResolutionContext<'_>,
    imports: Vec<PendingImport>,
    forwards: &Barrels<'_>,
) -> Result<(ImportScopes, Vec<Diagnostic>)> {
    let mut scopes = ImportScopes::default();
    let mut diagnostics = Vec::new();
    for item in imports {
        // A `use` inside an inline Rust module can resolve to an item owned by
        // this same source file. It changes lexical scope, not file coupling.
        if item.language == Language::Rust
            && context
                .local_path(&item)
                .is_some_and(|path| path == item.source_path)
        {
            continue;
        }
        let locals = context.local_targets(&item);
        let is_local = !locals.is_empty();
        if !is_local && settle_unresolved(graph, context, &item, &mut diagnostics)? {
            continue;
        }
        if is_local && let Some(path) = context.local_path(&item) {
            let forwarded = context.forwarded(&item, &forwards.paths);
            scopes
                .files
                .entry(item.source_path.clone())
                .or_default()
                .insert(path.clone());
            for binding in &item.import.bindings {
                let imported = scopes
                    .bindings
                    .entry(item.source_path.clone())
                    .or_default()
                    .entry(binding.local.clone())
                    .or_default();
                imported.insert(ImportedBinding {
                    path: path.clone(),
                    imported: binding.imported.clone(),
                    forwarded: false,
                });
                for defining in &forwarded {
                    imported.insert(ImportedBinding {
                        path: defining.clone(),
                        imported: binding.imported.clone(),
                        forwarded: true,
                    });
                }
            }
        }
        let targets = if is_local {
            locals
        } else {
            vec![add_package(graph, &item)?]
        };
        let evidence = if is_local && item.import.embedded {
            "repository file embedded at compile time"
        } else if is_local {
            "repository import resolved to a source file"
        } else {
            "external package import"
        };
        for target in targets {
            let provenance = parsed_provenance(item.extractor, Some(item.import.span.clone()))?
                .with_detail(format!("{evidence}; specifier: {}", item.import.target));
            let mut edge = Edge::new(item.source.clone(), target, EdgeKind::Imports, provenance);
            edge = edge.with_attribute(
                "coupling",
                if item.import.type_only {
                    "type-only"
                } else {
                    "runtime"
                },
            );
            graph.add_edge(edge)?;
        }
        if is_local && !forwards.is_empty() {
            add_forwarded_imports(graph, files, context, &item, forwards, &mut scopes)?;
        }
    }
    Ok((scopes, diagnostics))
}

/// Widens the import's reference scope to everything the barrel forwards,
/// but adds an import edge only to the files that provide a name it binds.
fn add_forwarded_imports(
    graph: &mut GraphBuilder,
    files: &BTreeMap<String, NodeId>,
    context: &ResolutionContext<'_>,
    item: &PendingImport,
    forwards: &Barrels<'_>,
    scopes: &mut ImportScopes,
) -> Result<()> {
    for defining in context.forwarded(item, &forwards.paths) {
        scopes
            .files
            .entry(item.source_path.clone())
            .or_default()
            .insert(defining);
    }
    let Some(entry) = context.local_path(item) else {
        return Ok(());
    };
    for defining in forwards.providers(&entry, &item.import.bindings) {
        let Some(target_id) = files.get(&defining) else {
            continue;
        };
        let provenance = parsed_provenance(item.extractor, Some(item.import.span.clone()))?
            .with_detail(format!(
                "import resolved through a re-export chain; specifier: {}",
                item.import.target
            ));
        graph.add_edge(Edge::new(
            item.source.clone(),
            target_id.clone(),
            EdgeKind::Imports,
            provenance,
        ))?;
    }
    Ok(())
}

/// Settles a specifier no indexed file matched. Returns `true` when the
/// import is fully handled here: an asset reference (an image, a font, a URL)
/// proves nothing and is dropped; a path that exists on disk was excluded by
/// scan policy and gets a node and an edge; a path matching nothing is a
/// resolver-gap diagnostic. Only a bare package specifier flows on.
fn settle_unresolved(
    graph: &mut GraphBuilder,
    context: &ResolutionContext<'_>,
    item: &PendingImport,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<bool> {
    match classify_specifier(item) {
        SpecifierClass::Asset => Ok(true),
        SpecifierClass::Local => {
            if let Some(path) = context.on_disk(item) {
                add_excluded_file_edge(graph, item, &path)?;
            } else {
                diagnostics.push(Diagnostic {
                    code: "import.unresolved".into(),
                    message: format!(
                        "{}: import specifier {} points inside the repository but no file matched",
                        item.source_path, item.import.target
                    ),
                    span: Some(item.import.span.clone()),
                });
            }
            Ok(true)
        }
        SpecifierClass::Package => Ok(false),
    }
}

/// Links a referenced repository file the scan policy left unindexed. The
/// node carries `scan_excluded` so consumers know it has no parsed evidence.
fn add_excluded_file_edge(
    graph: &mut GraphBuilder,
    item: &PendingImport,
    path: &str,
) -> Result<()> {
    let file = Node::new(format!("file:{path}"), path, NodeKind::File)?
        .with_attribute("scan_excluded", true);
    let id = file.id.clone();
    graph.add_node(file)?;
    let provenance = parsed_provenance(item.extractor, Some(item.import.span.clone()))?
        .with_detail(format!(
            "repository file excluded by scan policy; specifier: {}",
            item.import.target
        ));
    graph.add_edge(Edge::new(
        item.source.clone(),
        id,
        EdgeKind::Imports,
        provenance,
    ))?;
    Ok(())
}

fn add_package(graph: &mut GraphBuilder, item: &PendingImport) -> Result<NodeId> {
    let name = package_name(&item.language, &item.import.target);
    let package = Node::new(
        format!("package:{}:{}", item.language.as_str(), sanitize_id(&name)),
        name,
        NodeKind::Package,
    )?
    .with_language(item.language.as_str());
    let id = package.id.clone();
    graph.add_node(package)?;
    Ok(id)
}
