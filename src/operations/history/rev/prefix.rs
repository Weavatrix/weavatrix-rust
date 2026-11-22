//! Every stored object whose id starts with an abbreviated hex prefix.
//!
//! `weavatrix-git` looks objects up by full id only, so this reads the same
//! storage it reads, the loose fan-out directories and the sorted id table of
//! each version-2 pack index, for this repository and its alternates.

use std::collections::{BTreeSet, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use weavatrix_git::{HashKind, ObjectId, Repository};

/// Git's shortest accepted abbreviation.
pub(super) const MIN_ABBREV: usize = 4;
const MAX_ALTERNATES: usize = 32;

pub(super) fn candidates(repository: &Repository, prefix: &str) -> Result<Vec<ObjectId>, String> {
    let hash = repository.hash_kind();
    let prefix = prefix.to_ascii_lowercase();
    let mut found = BTreeSet::new();
    for directory in object_directories(repository.common_dir().join("objects"))? {
        loose(&directory, &prefix, hash, &mut found)?;
        packed(&directory.join("pack"), &prefix, hash, &mut found)?;
    }
    Ok(found.into_iter().collect())
}

fn loose(
    directory: &Path,
    prefix: &str,
    hash: HashKind,
    found: &mut BTreeSet<ObjectId>,
) -> Result<(), String> {
    let (fan, rest) = prefix.split_at(2);
    let entries = match fs::read_dir(directory.join(fan)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.to_string()),
    };
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if name.len() + 2 == hash.hex_len()
            && name.starts_with(rest)
            && let Ok(id) = ObjectId::from_hex_for(&format!("{fan}{name}"), hash)
        {
            found.insert(id);
        }
    }
    Ok(())
}

fn packed(
    pack: &Path,
    prefix: &str,
    hash: HashKind,
    found: &mut BTreeSet<ObjectId>,
) -> Result<(), String> {
    let entries = match fs::read_dir(pack) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.to_string()),
    };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path.extension().is_some_and(|value| value == "idx") {
            index_matches(&path, prefix, hash, found)
                .map_err(|error| format!("{}: {error}", path.display()))?;
        }
    }
    Ok(())
}

/// Reads only the fan-out table and the id run that shares the first byte.
fn index_matches(
    path: &Path,
    prefix: &str,
    hash: HashKind,
    found: &mut BTreeSet<ObjectId>,
) -> Result<(), String> {
    let mut file = File::open(path).map_err(|error| error.to_string())?;
    let mut header = vec![0_u8; 8 + 256 * 4];
    file.read_exact(&mut header)
        .map_err(|error| error.to_string())?;
    if header[..4] != [0xff, b't', b'O', b'c'] || header[4..8] != [0, 0, 0, 2] {
        return Err("only pack index version 2 is supported".to_owned());
    }
    let first = u8::from_str_radix(&prefix[..2], 16).map_err(|error| error.to_string())?;
    let fanout = |slot: usize| {
        let at = 8 + slot * 4;
        u64::from(u32::from_be_bytes([
            header[at],
            header[at + 1],
            header[at + 2],
            header[at + 3],
        ]))
    };
    let low = if first == 0 {
        0
    } else {
        fanout(usize::from(first) - 1)
    };
    let high = fanout(usize::from(first));
    if high <= low {
        return Ok(());
    }
    let width = u64::try_from(hash.bytes()).map_err(|error| error.to_string())?;
    file.seek(SeekFrom::Start(8 + 256 * 4 + low * width))
        .map_err(|error| error.to_string())?;
    let mut ids =
        vec![0_u8; usize::try_from((high - low) * width).map_err(|error| error.to_string())?];
    file.read_exact(&mut ids)
        .map_err(|error| error.to_string())?;
    for raw in ids.chunks_exact(hash.bytes()) {
        let id = ObjectId::from_bytes(raw).map_err(|error| error.to_string())?;
        if id.to_hex().starts_with(prefix) {
            found.insert(id);
        }
    }
    Ok(())
}

/// This repository's object directory and its `info/alternates` chain.
fn object_directories(primary: PathBuf) -> Result<Vec<PathBuf>, String> {
    let mut queue = VecDeque::from([primary]);
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    while let Some(directory) = queue.pop_front() {
        let identity = directory
            .canonicalize()
            .unwrap_or_else(|_| directory.clone());
        if !seen.insert(identity) || result.len() >= MAX_ALTERNATES {
            continue;
        }
        match fs::read_to_string(directory.join("info").join("alternates")) {
            Ok(value) => {
                for line in value.lines().map(str::trim) {
                    if line.is_empty() || line.starts_with('#') {
                        continue;
                    }
                    let path = Path::new(line);
                    queue.push_back(if path.is_absolute() {
                        path.to_owned()
                    } else {
                        directory.join(path)
                    });
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
        result.push(directory);
    }
    Ok(result)
}
