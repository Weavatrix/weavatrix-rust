//! Reference resolution in the scope each language actually gives a name.

mod go;
mod ids;
mod rust;
mod script;

pub(super) use script::resolve_route_handlers;

use super::imports::{ImportScopes, ImportedBinding};
use crate::language::{Language, ReferenceFact};
use crate::model::Result;
use ids::{id_file, imported_target, is_kind, single};
use std::collections::{BTreeSet, HashMap};
use weavatrix_graph::{Confidence, Edge, EdgeKind, EvidenceKind, GraphBuilder, NodeId, Provenance};

/// An import-proven binding. Runtime cycle detection trusts only this detail,
/// so a resolution keeps it whenever the target's file is one the referencing
/// file imports.
const IMPORT_DETAIL: &str = "resolved through an import of the defining module";
const FILE_DETAIL: &str = "resolved in the referencing file's own scope";

pub(super) struct PendingReference {
    pub source: NodeId,
    pub source_path: String,
    pub language: Language,
    pub extractor: &'static str,
    pub reference: ReferenceFact,
}

/// Every table resolution reads.
pub(super) struct Scope<'a> {
    pub symbols: &'a HashMap<Language, HashMap<String, Vec<NodeId>>>,
    pub per_file: &'a HashMap<String, HashMap<String, Vec<NodeId>>>,
    /// The declaring type or function of every owned symbol.
    pub owners: &'a HashMap<NodeId, String>,
    pub imports: &'a ImportScopes,
    /// The first of several `#[cfg]` variants of one item -> all of them.
    /// Only the first is in the symbol tables, so a name resolves to it.
    pub variants: &'a HashMap<NodeId, Vec<NodeId>>,
}

/// Resolves a referenced name in the scope the language actually gives it:
/// the defining file first, then the files it imports (including everything
/// reached through re-export barrels). Rust follows its module tree and Go its
/// package scope; neither binds a name merely because its final segment is
/// unique in the repository. Other non-script free references may still use
/// an unambiguous repository-wide declaration, but a script reference may
/// not: `JSON.parse`, `statSync(path).isFile`, `values.includes`, or a bare
/// `lines` parameter does not name an unrelated project symbol.
pub(super) fn resolve(
    graph: &mut GraphBuilder,
    scope: &Scope<'_>,
    references: Vec<PendingReference>,
) -> Result<()> {
    let resolutions = references
        .iter()
        .map(|item| resolve_name(scope, item))
        .collect::<Vec<_>>();
    let module_calls = rust::module_path_calls(&references, &resolutions);
    for (item, resolution) in references.into_iter().zip(resolutions) {
        let Some(resolution) = resolution else {
            continue;
        };
        if rust::restates_module_call(&item, &resolution, &module_calls) {
            continue;
        }
        let provenance = Provenance::new(
            item.extractor,
            EvidenceKind::Resolved,
            resolution.confidence,
        )?
        .with_span(item.reference.span)
        .with_detail(resolution.detail);
        for target in variant_targets(scope, &item.source, resolution.target) {
            graph.add_edge(Edge::new(
                item.source.clone(),
                target,
                item.reference.kind.clone(),
                provenance.clone(),
            ))?;
        }
    }
    Ok(())
}

/// Every `#[cfg]` variant of the resolved item: whichever one the build
/// compiles is the one referenced. A variant referring to its own name (a
/// recursive call) reaches only itself, since only it is compiled.
fn variant_targets(scope: &Scope<'_>, source: &NodeId, target: NodeId) -> Vec<NodeId> {
    match scope.variants.get(&target) {
        Some(variants) if variants.contains(source) => vec![source.clone()],
        Some(variants) => variants.clone(),
        None => vec![target],
    }
}

struct Resolution {
    target: NodeId,
    detail: &'static str,
    /// Proven through a Rust module path such as `spans::trim_pairs`.
    module_path: bool,
    /// High unless the binding rests on a name being unique rather than on a
    /// scope or a declared type.
    confidence: Confidence,
}

impl Resolution {
    fn new(target: NodeId, detail: &'static str) -> Self {
        Self {
            target,
            detail,
            module_path: false,
            confidence: Confidence::High,
        }
    }
}

fn resolve_name(scope: &Scope<'_>, item: &PendingReference) -> Option<Resolution> {
    let name = item.reference.name.as_str();
    match item.language {
        Language::Rust => return rust::resolve(scope, item, name),
        Language::Go => return go::resolve(scope, item, name),
        _ => {}
    }
    let script = matches!(
        item.language,
        Language::JavaScript | Language::TypeScript | Language::Swift
    );
    // Without a receiver-to-type binding, a final member segment is not a
    // scoped symbol name. Checking `parse` in the current/imported file for
    // `JSON.parse` would still erase semantic evidence and can bind to an
    // unrelated declaration. Property reads such as `report.lines` are member
    // segments exactly like member calls, so every qualified script reference
    // is refused, not only calls - except a member of an imported module.
    if script && item.reference.qualified {
        return script::module_member(scope, item, name);
    }
    if let Some(resolution) = lexical_resolution(scope, item, name) {
        return Some(resolution);
    }
    // A script reference not found in its lexical/import scope has no
    // evidence for a repository-wide binding: modules do not share a global
    // namespace, so a bare local such as a parameter named `lines` must not
    // bind to a same-named symbol in an unrelated file. This also covers
    // complex receivers whose concrete name cannot be represented
    // (`statSync(path).isFile`).
    if script {
        return None;
    }
    repository_unique(scope, item, name)
}

/// The defining file, then an exact import binding, then exactly one
/// imported file that defines the name.
fn lexical_resolution(
    scope: &Scope<'_>,
    item: &PendingReference,
    name: &str,
) -> Option<Resolution> {
    in_file(scope, item, name)
        // An exact import binding maps the local call name back to the name
        // exported by this specific module. This resolves
        // `import { original as local }` without guessing that some unrelated
        // repository declaration named `local` was intended.
        .or_else(|| import_binding_resolution(item, name, scope))
        // The fallback for older facts and re-export barrels that do not
        // expose an exact pair.
        .or_else(|| imported_file_resolution(item, name, scope))
}

/// The defining file wins: a local definition shadows every import.
fn in_file(scope: &Scope<'_>, item: &PendingReference, name: &str) -> Option<Resolution> {
    let calls = item.reference.kind == EdgeKind::Calls;
    let target = unique_in_file(&item.source_path, name, scope.per_file, calls)?;
    (target != item.source || calls).then(|| Resolution::new(target, FILE_DETAIL))
}

/// Python, Java and the other non-script languages can still use a
/// repository-unique declaration for a free name.
fn repository_unique(scope: &Scope<'_>, item: &PendingReference, name: &str) -> Option<Resolution> {
    let defined = scope.symbols.get(&item.language)?.get(name)?;
    let mut repository_wide = defined
        .iter()
        .filter(|target| **target != item.source || item.reference.kind == EdgeKind::Calls);
    let only = repository_wide.next()?;
    repository_wide
        .next()
        .is_none()
        .then(|| Resolution::new(only.clone(), "unique repository symbol match"))
}

fn import_binding_resolution(
    item: &PendingReference,
    name: &str,
    scope: &Scope<'_>,
) -> Option<Resolution> {
    let bindings = scope.imports.bindings(&item.source_path, name);
    let prefer_callable = item.reference.kind == EdgeKind::Calls;
    let direct = binding_targets(bindings, false, item, scope.per_file, prefer_callable);
    if direct.len() == 1 {
        return Some(Resolution::new(
            direct.into_iter().next()?,
            "resolved through an exact imported-name binding",
        ));
    }
    if !direct.is_empty() {
        return None;
    }
    let forwarded = binding_targets(bindings, true, item, scope.per_file, prefer_callable);
    if forwarded.len() != 1 {
        return None;
    }
    Some(Resolution::new(
        forwarded.into_iter().next()?,
        "resolved through an exact imported-name binding",
    ))
}

fn imported_file_resolution(
    item: &PendingReference,
    name: &str,
    scope: &Scope<'_>,
) -> Option<Resolution> {
    let mut targets = scope
        .imports
        .files(&item.source_path)
        .into_iter()
        .flatten()
        .filter_map(|path| {
            unique_in_file(
                path,
                name,
                scope.per_file,
                item.reference.kind == EdgeKind::Calls,
            )
        })
        .filter(|target| *target != item.source);
    let target = targets.next()?;
    targets
        .next()
        .is_none()
        .then_some(Resolution::new(target, IMPORT_DETAIL))
}

fn binding_targets(
    bindings: Option<&BTreeSet<ImportedBinding>>,
    forwarded: bool,
    item: &PendingReference,
    per_file: &HashMap<String, HashMap<String, Vec<NodeId>>>,
    prefer_callable: bool,
) -> BTreeSet<NodeId> {
    bindings
        .into_iter()
        .flatten()
        .filter(|binding| binding.forwarded == forwarded)
        .filter_map(|binding| {
            unique_in_file(&binding.path, &binding.imported, per_file, prefer_callable)
        })
        .filter(|target| *target != item.source)
        .collect()
}

/// The single symbol a file defines under this name, if the file defines it
/// exactly once. Overloads inside one file stay unresolved rather than
/// resolving to an arbitrary one of them.
fn unique_in_file(
    path: &str,
    name: &str,
    per_file: &HashMap<String, HashMap<String, Vec<NodeId>>>,
    prefer_callable: bool,
) -> Option<NodeId> {
    let defined = per_file.get(path)?.get(name)?;
    if defined.len() == 1 {
        return Some(defined[0].clone());
    }
    if !prefer_callable {
        return None;
    }
    // Script classes are indexed as struct nodes, so both spellings count.
    single(defined.iter().filter(|target| {
        ["function", "method", "class", "struct"]
            .iter()
            .any(|kind| is_kind(target, kind))
    }))
}
