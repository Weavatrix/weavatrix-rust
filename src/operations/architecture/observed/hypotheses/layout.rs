//! File-local and cross-file shapes. Names stay in the rule table.

use super::rules::Shape;
use super::scan::Index;
use super::shape::{self, Mark};
use std::collections::{BTreeMap, BTreeSet};

pub(super) enum Reach {
    Thin,
    Fat,
}

pub(super) enum HubSplit {
    Open,
    Coupled,
}

pub(super) fn files(index: &Index, marks: &mut BTreeMap<Shape, Mark>) {
    let mut struct_dirs = BTreeSet::new();
    for hit in &index.symbols {
        if hit.kind == "struct" {
            struct_dirs.insert(shape::dir(&hit.path));
        }
    }
    held_static(index, marks);
    shared_static(index, marks);
    facade(index, marks);
    if !index.endpoints.is_empty() && struct_dirs.len() >= 2 {
        shape::keep(marks, Shape::ThreeRoles, "endpoints", "");
    }
    front_door(index, marks);
}

fn held_static(index: &Index, marks: &mut BTreeMap<Shape, Mark>) {
    for link in &index.refs {
        if link.from_kind == "static" && link.to_kind == "struct" && link.from_path == link.to_path
        {
            shape::keep(
                marks,
                Shape::SingleInstance,
                &link.to_label,
                &link.from_path,
            );
            return;
        }
    }
}

fn shared_static(index: &Index, marks: &mut BTreeMap<Shape, Mark>) {
    for link in &index.refs {
        if link.from_kind != "static" || link.to_kind != "struct" || link.from_path == link.to_path
        {
            continue;
        }
        let mut sharers = BTreeSet::new();
        for other in &index.refs {
            if other.to_label == link.to_label && other.from_path != link.to_path {
                sharers.insert(other.from_path.as_str());
            }
        }
        if sharers.len() >= 2 {
            shape::keep(marks, Shape::Flyweight, &link.to_label, &link.from_path);
            return;
        }
    }
}

fn facade(index: &Index, marks: &mut BTreeMap<Shape, Mark>) {
    let Some((Reach::Thin, label, path)) = front_reach(index) else {
        return;
    };
    shape::keep(marks, Shape::Facade, &label, &path);
}

pub(super) fn front_reach(index: &Index) -> Option<(Reach, String, String)> {
    let mut functions: BTreeMap<&str, usize> = BTreeMap::new();
    for hit in &index.symbols {
        if hit.kind == "function" {
            *functions.entry(hit.path.as_str()).or_default() += 1;
        }
    }
    let mut seen: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut dirs: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut paths: BTreeMap<&str, &str> = BTreeMap::new();
    for link in &index.refs {
        if link.from_kind != "function" {
            continue;
        }
        if !matches!(link.to_kind.as_str(), "struct" | "trait" | "enum") {
            continue;
        }
        seen.entry(link.from_label.as_str())
            .or_default()
            .insert(link.to_label.as_str());
        dirs.entry(link.from_label.as_str())
            .or_default()
            .insert(shape::dir(&link.to_path));
        paths
            .entry(link.from_label.as_str())
            .or_insert(link.from_path.as_str());
    }
    for (label, targets) in seen {
        let dir_count = dirs.get(label).map_or(0, BTreeSet::len);
        if targets.len() < 4 || dir_count < 3 {
            continue;
        }
        let path = paths.get(label).copied().unwrap_or("");
        let thin = functions.get(path).copied().unwrap_or(0) <= 2;
        if thin {
            return Some((Reach::Thin, label.to_owned(), path.to_owned()));
        }
        if targets.len() >= 6 && dir_count >= 4 {
            return Some((Reach::Fat, label.to_owned(), path.to_owned()));
        }
    }
    None
}

fn front_door(index: &Index, marks: &mut BTreeMap<Shape, Mark>) {
    if index.endpoints.len() != 1 {
        return;
    }
    let Some(path) = index.endpoints.iter().next() else {
        return;
    };
    let labels = index
        .refs
        .iter()
        .filter(|link| link.from_path == *path)
        .map(|link| link.to_label.as_str())
        .collect::<BTreeSet<_>>();
    if labels.len() >= 3 {
        shape::keep(marks, Shape::FrontDoor, "endpoints", path);
    }
}

pub(super) fn links(index: &Index, marks: &mut BTreeMap<Shape, Mark>) {
    mutual(index, marks);
    fanout(index, marks);
    if let Some((HubSplit::Open, label, path)) = hub_split(index) {
        shape::keep(marks, Shape::Hub, &label, &path);
    }
    state_link(index, marks);
}

fn mutual(index: &Index, marks: &mut BTreeMap<Shape, Mark>) {
    let mut forward: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for link in &index.refs {
        if link.to_kind == "struct" && link.from_path != link.to_path {
            forward
                .entry(link.from_path.as_str())
                .or_default()
                .insert(link.to_path.as_str());
        }
    }
    for (from, targets) in &forward {
        for target in targets {
            if forward.get(target).is_some_and(|back| back.contains(from))
                && *from < *target
                && trait_between(index, from, target)
            {
                shape::keep(marks, Shape::Mutual, "pair", from);
                return;
            }
        }
    }
}

fn fanout(index: &Index, marks: &mut BTreeMap<Shape, Mark>) {
    let mut incoming: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for link in &index.refs {
        if link.from_path == link.to_path {
            continue;
        }
        incoming
            .entry(link.to_label.as_str())
            .or_default()
            .insert(link.from_path.as_str());
    }
    for (label, sources) in &incoming {
        let trait_label = index
            .symbols
            .iter()
            .any(|hit| hit.kind == "trait" && hit.label == *label);
        if sources.len() >= 4 && trait_label {
            shape::keep(marks, Shape::Fanout, label, "");
            break;
        }
    }
}

pub(super) fn hub_split(index: &Index) -> Option<(HubSplit, String, String)> {
    let mut incoming: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut outgoing: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for link in &index.refs {
        if link.from_path == link.to_path {
            continue;
        }
        incoming
            .entry(link.to_label.as_str())
            .or_default()
            .insert(link.from_path.as_str());
        if link.to_kind == "struct" {
            outgoing
                .entry(link.from_path.as_str())
                .or_default()
                .insert(link.to_label.as_str());
        }
    }
    for (path, targets) in &outgoing {
        let Some(named) = index
            .symbols
            .iter()
            .find(|hit| hit.kind == "struct" && hit.path == *path)
        else {
            continue;
        };
        let callers = incoming.get(named.label.as_str()).map_or(0, BTreeSet::len);
        if targets.len() < 4 || callers < 2 {
            continue;
        }
        let split = if !coupled(index, targets) {
            HubSplit::Open
        } else if targets.len() >= 6 && callers >= 3 {
            HubSplit::Coupled
        } else {
            continue;
        };
        return Some((split, named.label.clone(), (*path).to_owned()));
    }
    None
}

fn coupled(index: &Index, targets: &BTreeSet<&str>) -> bool {
    index.refs.iter().any(|link| {
        targets.contains(link.to_label.as_str())
            && index.symbols.iter().any(|hit| {
                hit.kind == "struct"
                    && hit.path == link.from_path
                    && hit.label != link.to_label
                    && targets.contains(hit.label.as_str())
            })
    })
}

fn trait_between(index: &Index, left: &str, right: &str) -> bool {
    index.impls.iter().any(|item| {
        let other = if item.source_path == left {
            right
        } else if item.source_path == right {
            left
        } else {
            return false;
        };
        let referenced = index
            .refs
            .iter()
            .any(|link| link.from_path == other && link.to_label == item.trait_label);
        let imported = index.imports.get(other).is_some_and(|names| {
            names.contains(&item.trait_label) || names.contains(&item.trait_path)
        });
        referenced || imported
    })
}

fn state_link(index: &Index, marks: &mut BTreeMap<Shape, Mark>) {
    for item in &index.impls {
        for link in &index.refs {
            if link.from_path != item.source_path || link.to_kind != "struct" {
                continue;
            }
            if link.to_path == item.source_path {
                continue;
            }
            let implements = index.impls.iter().any(|other| {
                other.trait_label == item.trait_label && other.source_path == link.to_path
            });
            let knows_trait = index
                .refs
                .iter()
                .any(|back| back.from_path == link.to_path && back.to_label == item.trait_label);
            if !implements && knows_trait {
                shape::keep(
                    marks,
                    Shape::StateLink,
                    &item.trait_label,
                    &item.source_path,
                );
                return;
            }
        }
    }
}
