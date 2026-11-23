//! Re-export barrels, and which modules behind one an import really reaches.
//!
//! A barrel forwards the surfaces of several modules. An import of the barrel
//! depends on the modules that provide the names it binds, not on every
//! module the barrel forwards: `import { a } from './index'` reaches `a.js`
//! even when `index` also forwards `b.js`, and `use crate::Engine` reaches the
//! module behind `pub use engine::Engine`, not the one behind `pub use ops::Op`.
//! An import that binds no name the parser can prove - a side-effect or
//! namespace import, a `require` - names no defining module at all; the
//! import of the barrel and the barrel's own re-export edges stay the evidence.

use crate::language::ImportBindingFact;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use weavatrix_graph::NodeId;

const MAX_DEPTH: usize = 4;
const MAX_TARGETS: usize = 16;

/// One re-export a barrel declares.
struct Forward {
    target: String,
    /// Name the barrel exports -> name in `target`. `None` forwards every
    /// name the target has (`export * from`, `pub use x::*`).
    names: Option<Vec<(String, String)>>,
}

pub(super) struct Barrels<'a> {
    /// Barrel -> every file it forwards, the scope reference resolution reads.
    pub(super) paths: BTreeMap<String, Vec<String>>,
    named: BTreeMap<String, Vec<Forward>>,
    /// Per-file symbol tables: a wildcard forward provides only what its
    /// target declares or forwards in turn.
    symbols: &'a HashMap<String, HashMap<String, Vec<NodeId>>>,
}

impl<'a> Barrels<'a> {
    pub(super) fn new(symbols: &'a HashMap<String, HashMap<String, Vec<NodeId>>>) -> Self {
        Self {
            paths: BTreeMap::new(),
            named: BTreeMap::new(),
            symbols,
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    /// Records that `barrel` re-exports `target` with these bindings.
    pub(super) fn add(&mut self, barrel: &str, target: &str, bindings: &[ImportBindingFact]) {
        self.paths
            .entry(barrel.to_owned())
            .or_default()
            .push(target.to_owned());
        let wildcard = bindings.is_empty() || bindings.iter().any(|binding| binding.local == "*");
        let names = (!wildcard).then(|| {
            bindings
                .iter()
                .map(|binding| (binding.local.clone(), binding.imported.clone()))
                .collect()
        });
        self.named
            .entry(barrel.to_owned())
            .or_default()
            .push(Forward {
                target: target.to_owned(),
                names,
            });
    }

    /// The files behind `entry` that provide a name `bindings` import,
    /// following explicit re-exports first and wildcard ones only to a file
    /// that declares or forwards the name.
    pub(super) fn providers(&self, entry: &str, bindings: &[ImportBindingFact]) -> Vec<String> {
        let mut found = BTreeSet::new();
        for binding in bindings.iter().filter(|binding| binding.imported != "*") {
            self.provide(entry, &binding.imported, 0, &mut found);
        }
        found.remove(entry);
        found.into_iter().take(MAX_TARGETS).collect()
    }

    /// Whether `file` makes `name` available, adding every file behind it
    /// that the name is forwarded through or defined in.
    fn provide(&self, file: &str, name: &str, depth: usize, found: &mut BTreeSet<String>) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        let forwards = self.named.get(file).map_or(&[][..], Vec::as_slice);
        let mut explicit = false;
        for forward in forwards {
            let Some(names) = &forward.names else {
                continue;
            };
            for (_, inner) in names.iter().filter(|(exported, _)| exported == name) {
                explicit = true;
                found.insert(forward.target.clone());
                if inner != "*" {
                    self.provide(&forward.target, inner, depth + 1, found);
                }
            }
        }
        if explicit || self.declares(file, name) {
            return true;
        }
        // `export *` never forwards a default export.
        if name == "default" {
            return false;
        }
        let mut provided = false;
        for forward in forwards.iter().filter(|forward| forward.names.is_none()) {
            let mut below = BTreeSet::new();
            if self.provide(&forward.target, name, depth + 1, &mut below) {
                found.insert(forward.target.clone());
                found.extend(below);
                provided = true;
            }
        }
        provided
    }

    fn declares(&self, file: &str, name: &str) -> bool {
        self.symbols
            .get(file)
            .is_some_and(|names| names.contains_key(name))
    }
}

#[cfg(test)]
mod tests {
    use super::Barrels;
    use crate::language::ImportBindingFact;
    use std::collections::HashMap;
    use weavatrix_graph::NodeId;

    fn binding(imported: &str, local: &str) -> ImportBindingFact {
        ImportBindingFact {
            imported: imported.to_owned(),
            local: local.to_owned(),
        }
    }

    fn declared(entries: &[(&str, &str)]) -> HashMap<String, HashMap<String, Vec<NodeId>>> {
        let mut symbols = HashMap::<String, HashMap<String, Vec<NodeId>>>::new();
        for (file, name) in entries {
            symbols
                .entry((*file).to_owned())
                .or_default()
                .insert((*name).to_owned(), Vec::new());
        }
        symbols
    }

    #[test]
    fn an_import_reaches_only_the_modules_that_provide_its_names() {
        let symbols = declared(&[("c.js", "c"), ("d.js", "d")]);
        let mut barrels = Barrels::new(&symbols);
        barrels.add("index.js", "a.js", &[binding("a", "a")]);
        barrels.add("index.js", "b.js", &[binding("b", "b")]);
        barrels.add("index.js", "r.js", &[binding("inner", "renamed")]);
        barrels.add("index.js", "c.js", &[]);
        barrels.add("index.js", "d.js", &[]);
        let reach = |names: &[ImportBindingFact]| barrels.providers("index.js", names);
        assert_eq!(reach(&[binding("a", "a")]), ["a.js"]);
        assert_eq!(reach(&[binding("renamed", "x")]), ["r.js"]);
        assert_eq!(
            reach(&[binding("c", "c")]),
            ["c.js"],
            "wildcard by declaration"
        );
        assert_eq!(
            reach(&[binding("a", "a"), binding("d", "d")]),
            ["a.js", "d.js"]
        );
        assert!(reach(&[binding("*", "ns")]).is_empty(), "namespace import");
        assert!(reach(&[]).is_empty(), "side-effect import");
        assert!(reach(&[binding("missing", "m")]).is_empty());
    }

    #[test]
    fn chains_follow_the_name_through_each_barrel() {
        let symbols = declared(&[("leaf.rs", "Engine")]);
        let mut barrels = Barrels::new(&symbols);
        barrels.add("lib.rs", "mid.rs", &[binding("Engine", "Engine")]);
        barrels.add("lib.rs", "ops.rs", &[binding("Op", "Op")]);
        barrels.add("mid.rs", "leaf.rs", &[binding("*", "*")]);
        barrels.add("mid.rs", "other.rs", &[binding("Other", "Other")]);
        assert_eq!(
            barrels.providers("lib.rs", &[binding("Engine", "Engine")]),
            ["leaf.rs", "mid.rs"]
        );
    }
}
