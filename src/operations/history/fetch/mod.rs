//! Shallow checkout of one remote. This is the history operation that launches
//! `git`. `git_history` still reads objects in the active repository.
//!
//! The two side effects live in one file each: `git` holds the only process
//! launch in the crate, and `cache` holds the only writes and deletions the
//! library performs. Both stay inside the fetch cache.

mod accept;
mod cache;
mod launch;

use crate::engine::RepositoryState;
use crate::operations::{arg_str, optional_str, reject_unknown_arguments};
use accept::{accept_ref, accept_url, identity};
use blazingly_json::{Value, json};
use cache::{path_text, plain_path};
use launch::git;
use std::path::Path;

pub fn fetch(state: &RepositoryState, args: &Value) -> Result<Value, String> {
    reject_unknown_arguments("git_fetch", args, &["url", "ref"])?;
    let url = accept_url(arg_str(args, "url")?)?;
    let requested = optional_str(args, "ref")?.map(accept_ref).transpose()?;
    let refspec = requested.unwrap_or_else(|| "HEAD".to_owned());
    let identity = identity(&url)?;
    let cache = cache::ensure_root(state.root())?;
    let id = cache::fingerprint(&identity);
    let dest = cache.join(&id);
    let _lock = cache::acquire_lock(&cache.join(format!("{id}.lock")))?;
    let reused = prepare(&dest, &url, &identity)?;
    git(
        "fetch",
        Some(&dest),
        &["fetch", "--depth", "1", "origin", &refspec],
    )?;
    git(
        "checkout",
        Some(&dest),
        &["checkout", "--force", "--detach", "FETCH_HEAD"],
    )?;
    let commit = git("rev-parse", Some(&dest), &["rev-parse", "HEAD"])?;
    if commit.len() != 40 || !commit.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("git rev-parse did not return a commit".to_owned());
    }
    Ok(json!({
        "status": "COMPLETE",
        "url": url,
        "ref": refspec,
        "commit": commit,
        "checkout": path_text(&plain_path(&dest)),
        "depth": 1,
        "reused": reused,
        "active_root": state.root(),
    }))
}

fn prepare(dest: &Path, url: &str, identity: &str) -> Result<bool, String> {
    if dest
        .symlink_metadata()
        .is_ok_and(|meta| meta.file_type().is_symlink())
    {
        return Err("fetch cache path is a symlink".to_owned());
    }
    if dest.join(".git").is_dir() {
        if cache::read_marker(dest)?.is_some_and(|found| found != identity) {
            return Err("fetch cache entry does not match this url".to_owned());
        }
        cache::write_marker(dest, identity)?;
        ensure_origin(dest, url)?;
        return Ok(true);
    }
    if dest.exists() {
        cache::remove_path(dest)?;
    }
    let dest_arg = path_text(&plain_path(dest));
    git("init", None, &["init", "-q", &dest_arg])?;
    ensure_origin(dest, url)?;
    cache::write_marker(dest, identity)?;
    Ok(false)
}

fn ensure_origin(dest: &Path, url: &str) -> Result<(), String> {
    let listed = git("remote", Some(dest), &["remote"])?;
    if listed.split_whitespace().any(|name| name == "origin") {
        git("remote", Some(dest), &["remote", "set-url", "origin", url])?;
    } else {
        git("remote", Some(dest), &["remote", "add", "origin", url])?;
    }
    Ok(())
}
