//! Which directories one subsystem spans.
//!
//! Every directory starts as its own unit. Two units merge while their shared
//! file pairs reach `resolution` and the merge raises modularity, so a pair of
//! big directories needs proportionally more coupling than a pair of small
//! ones and one weak bridge never fuses the repository. Modularity is taken
//! within each connected part, so adding a group that couples with nothing
//! already there changes no existing merge. Edges that touch a shared utility
//! do not vote. A unit left with a single file then joins the unit it couples
//! with most.

use super::projection::{Pair, directory};
use std::collections::{BTreeMap, BTreeSet};

/// Maps every directory that holds a product file to its subsystem key, the
/// smallest directory name among the units merged into it.
pub(super) fn merge_units(
    files: &BTreeSet<&str>,
    pairs: &[Pair],
    hubs: &BTreeSet<String>,
    resolution: u64,
) -> BTreeMap<String, String> {
    let mut groups = Groups::new(files, pairs, hubs);
    while let Some((left, right)) = groups.best_merge(resolution) {
        groups.join(&left, &right);
    }
    groups.attach_single_files(pairs, hubs);
    groups.key_of
}

struct Groups {
    /// Directory -> key of the group that holds it.
    key_of: BTreeMap<String, String>,
    /// Group key -> files in it.
    files: BTreeMap<String, u64>,
    /// Group key -> coupling degree (internal pairs count twice).
    degree: BTreeMap<String, u64>,
    /// Ordered group key pair -> shared non-utility file pairs.
    shared: BTreeMap<(String, String), u64>,
    /// Group key -> non-utility file pairs of its connected part.
    total: BTreeMap<String, u64>,
}

impl Groups {
    fn new(files: &BTreeSet<&str>, pairs: &[Pair], hubs: &BTreeSet<String>) -> Self {
        let mut groups = Self {
            key_of: BTreeMap::new(),
            files: BTreeMap::new(),
            degree: BTreeMap::new(),
            shared: BTreeMap::new(),
            total: BTreeMap::new(),
        };
        for path in files {
            let unit = directory(path);
            groups.key_of.insert(unit.clone(), unit.clone());
            *groups.files.entry(unit).or_default() += 1;
        }
        for pair in pairs {
            if !votes(pair, hubs) {
                continue;
            }
            *groups.degree.entry(pair.left_dir.clone()).or_default() += 1;
            *groups.degree.entry(pair.right_dir.clone()).or_default() += 1;
            if pair.left_dir != pair.right_dir {
                *groups
                    .shared
                    .entry(ordered(&pair.left_dir, &pair.right_dir))
                    .or_default() += 1;
            }
        }
        groups.component_totals(pairs, hubs);
        groups
    }

    /// Every unit's `m`: the non-utility file pairs of the connected part of
    /// the projection it sits in, so a group that couples with nothing here
    /// cannot move a merge decision here.
    fn component_totals(&mut self, pairs: &[Pair], hubs: &BTreeSet<String>) {
        let mut root = self
            .key_of
            .keys()
            .map(|unit| (unit.clone(), unit.clone()))
            .collect::<BTreeMap<_, _>>();
        let find = |root: &BTreeMap<String, String>, unit: &str| {
            let mut current = unit.to_owned();
            while let Some(next) = root.get(&current).filter(|next| **next != current) {
                current.clone_from(next);
            }
            current
        };
        for (left, right) in self.shared.keys() {
            let (low, high) = ordered(&find(&root, left), &find(&root, right));
            if low != high {
                root.insert(high, low);
            }
        }
        let mut totals = BTreeMap::<String, u64>::new();
        for pair in pairs {
            if votes(pair, hubs) {
                *totals.entry(find(&root, &pair.left_dir)).or_default() += 1;
            }
        }
        for unit in self.key_of.keys() {
            let total = totals.get(&find(&root, unit)).copied().unwrap_or(0);
            self.total.insert(unit.clone(), total);
        }
    }

    /// The merge with the largest modularity gain among those backed by at
    /// least `resolution` file pairs. The gain of joining `a` and `b` is
    /// `w/m - deg(a)*deg(b)/(2m^2)`; scaled by `2m^2` it is the integer
    /// `2m*w - deg(a)*deg(b)`, compared exactly.
    fn best_merge(&self, resolution: u64) -> Option<(String, String)> {
        let mut best: Option<(u128, &(String, String))> = None;
        for (key, weight) in &self.shared {
            if *weight < resolution {
                continue;
            }
            let doubled = u128::from(self.total.get(&key.0).copied().unwrap_or(0)) * 2;
            let gain = doubled * u128::from(*weight);
            let cost = u128::from(self.degree_of(&key.0)) * u128::from(self.degree_of(&key.1));
            if gain <= cost {
                continue;
            }
            let score = gain - cost;
            if best.is_none_or(|(top, _)| score > top) {
                best = Some((score, key));
            }
        }
        best.map(|(_, key)| key.clone())
    }

    fn degree_of(&self, key: &str) -> u64 {
        self.degree.get(key).copied().unwrap_or(0)
    }

    /// Folds `right` into `left`; `left < right`, so the key stays the
    /// smallest directory name.
    fn join(&mut self, left: &str, right: &str) {
        for key in self.key_of.values_mut() {
            if key == right {
                left.clone_into(key);
            }
        }
        let files = self.files.remove(right).unwrap_or(0);
        *self.files.entry(left.to_owned()).or_default() += files;
        let degree = self.degree.remove(right).unwrap_or(0);
        *self.degree.entry(left.to_owned()).or_default() += degree;
        // Both sides share one connected part, so `left` keeps its total.
        self.total.remove(right);
        let shared = std::mem::take(&mut self.shared);
        for ((a, b), weight) in shared {
            let a = if a == right { left.to_owned() } else { a };
            let b = if b == right { left.to_owned() } else { b };
            if a != b {
                *self.shared.entry(ordered(&a, &b)).or_default() += weight;
            }
        }
    }

    /// A group of one file joins the group it shares the most file pairs
    /// with, utility edges included, since that is the only evidence it has.
    /// A shared utility would join whichever user happens to be strongest,
    /// so it joins only its parent module's group, and stays alone without
    /// one.
    fn attach_single_files(&mut self, pairs: &[Pair], hubs: &BTreeSet<String>) {
        let lone = pairs
            .iter()
            .flat_map(|pair| [(&pair.left, &pair.left_dir), (&pair.right, &pair.right_dir)])
            .filter(|(_, unit)| self.single(unit))
            .map(|(path, unit)| (path.clone(), unit.clone()))
            .collect::<BTreeMap<_, _>>();
        for (path, unit) in lone {
            if !self.single(&unit) {
                continue;
            }
            let own = self.key_of[&unit].clone();
            let parent = hubs
                .contains(&path)
                .then(|| self.key_of.get(&directory(&unit)).cloned());
            let mut weights = BTreeMap::<String, u64>::new();
            for pair in pairs {
                let other = if pair.left == path {
                    &pair.right_dir
                } else if pair.right == path {
                    &pair.left_dir
                } else {
                    continue;
                };
                let key = &self.key_of[other];
                let allowed = parent
                    .as_ref()
                    .is_none_or(|parent| parent.as_ref() == Some(key));
                if *key != own && allowed {
                    *weights.entry(key.clone()).or_default() += 1;
                }
            }
            let target = weights
                .into_iter()
                .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)));
            if let Some((target, _)) = target {
                let (left, right) = ordered(&own, &target);
                self.join(&left, &right);
            }
        }
    }

    fn single(&self, unit: &str) -> bool {
        self.key_of
            .get(unit)
            .and_then(|key| self.files.get(key))
            .is_some_and(|count| *count == 1)
    }
}

pub(super) fn ordered(left: &str, right: &str) -> (String, String) {
    if left <= right {
        (left.to_owned(), right.to_owned())
    } else {
        (right.to_owned(), left.to_owned())
    }
}

/// Whether a file pair is evidence that its two directories form one
/// subsystem: a pair that touches a shared utility is not.
fn votes(pair: &Pair, hubs: &BTreeSet<String>) -> bool {
    !hubs.contains(&pair.left) && !hubs.contains(&pair.right)
}
