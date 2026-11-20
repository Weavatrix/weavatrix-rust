//! The fetch cache on disk: where it lives, its per-url entry, the marker that
//! names the url an entry belongs to, and the lock around one fetch. Every
//! write and deletion `git_fetch` performs itself is in this file.

use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

/// The cache directory for `active`, created when it is missing.
pub(super) fn ensure_root(active: &Path) -> Result<PathBuf, String> {
    let cache = cache_root(active);
    fs::create_dir_all(&cache)
        .map_err(|error| format!("cannot create the fetch cache: {error}"))?;
    Ok(cache)
}

fn cache_root(active: &Path) -> PathBuf {
    if let Some(home) = std::env::var_os("WEAVATRIX_FETCH_HOME") {
        return PathBuf::from(home);
    }
    if path_is_under_temp(active) {
        return std::env::temp_dir().join("weavatrix-fetches");
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map_or_else(std::env::temp_dir, PathBuf::from);
    home.join(".weavatrix").join("fetches")
}

fn path_is_under_temp(path: &Path) -> bool {
    canonical_plain(path).starts_with(canonical_plain(&std::env::temp_dir()))
}

fn canonical_plain(path: &Path) -> PathBuf {
    let resolved = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let plain = plain_path(&resolved);
    if cfg!(windows) {
        PathBuf::from(plain.to_string_lossy().to_ascii_lowercase())
    } else {
        plain
    }
}

pub(super) fn plain_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
}

pub(super) fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

pub(super) fn fingerprint(identity: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"weavatrix-fetch-v1\0");
    hasher.update(identity.as_bytes());
    let mut encoded = String::with_capacity(32);
    for byte in hasher.finalize().iter().take(16) {
        let _ = write!(encoded, "{byte:02x}");
    }
    encoded
}

fn marker_path(dest: &Path) -> PathBuf {
    dest.join(".weavatrix-fetch")
}

pub(super) fn read_marker(dest: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(marker_path(dest)) {
        Ok(text) => Ok(Some(text.trim().to_owned())),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("cannot read the fetch marker: {error}")),
    }
}

pub(super) fn write_marker(dest: &Path, identity: &str) -> Result<(), String> {
    fs::write(marker_path(dest), identity)
        .map_err(|error| format!("cannot write the fetch marker: {error}"))
}

pub(super) fn remove_path(path: &Path) -> Result<(), String> {
    let result = if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    result.map_err(|error| format!("cannot replace the fetch cache entry: {error}"))
}

pub(super) struct Lock(PathBuf);

impl Drop for Lock {
    fn drop(&mut self) {
        fs::remove_dir(&self.0).ok();
    }
}

pub(super) fn acquire_lock(path: &Path) -> Result<Lock, String> {
    for attempt in 0..40 {
        match fs::create_dir(path) {
            Ok(()) => return Ok(Lock(path.to_owned())),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                if attempt == 0 && lock_is_stale(path) {
                    fs::remove_dir(path).ok();
                    continue;
                }
                thread::sleep(Duration::from_millis(50));
            }
            Err(error) => return Err(format!("cannot lock the fetch cache: {error}")),
        }
    }
    Err("another git_fetch for this url is in progress".to_owned())
}

fn lock_is_stale(path: &Path) -> bool {
    fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|modified| modified.elapsed().ok())
        .is_some_and(|age| age > Duration::from_secs(600))
}
