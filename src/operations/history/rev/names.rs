//! The object a bare revision name stands for, in Git's precedence: a full
//! object id, then `refs/<name>`, `refs/tags/<name>`, `refs/heads/<name>`,
//! `refs/remotes/<name>` and `refs/remotes/<name>/HEAD` (loose and packed),
//! then a unique abbreviated object id.

use super::prefix::{self, MIN_ABBREV};
use weavatrix_git::{GitError, ObjectId, Repository};

/// Most candidates an ambiguity error lists by id.
const LISTED: usize = 16;

pub(super) fn resolve(repository: &Repository, name: &str) -> Result<ObjectId, String> {
    let hash = repository.hash_kind();
    let hex = name.bytes().all(|byte| byte.is_ascii_hexdigit());
    if hex && name.len() == hash.hex_len() {
        let id = ObjectId::from_hex_for(&name.to_ascii_lowercase(), hash)
            .map_err(|error| error.to_string())?;
        return present(repository, id, name);
    }
    if name == "FETCH_HEAD" {
        return fetch_head(repository);
    }
    if let Some(id) = reference(repository, name)? {
        return Ok(id);
    }
    if hex && name.len() >= MIN_ABBREV && name.len() < hash.hex_len() {
        return abbreviated(repository, name);
    }
    Err(format!(
        "unknown revision {name:?}: no reference refs/{name}, refs/tags/{name}, refs/heads/{name} \
         or refs/remotes/{name} exists, and it is not an object id or a hex prefix of at least \
         {MIN_ABBREV} characters"
    ))
}

fn reference(repository: &Repository, name: &str) -> Result<Option<ObjectId>, String> {
    let mut candidates = Vec::with_capacity(6);
    // A bare name is only looked up as itself when it is a full ref path or a
    // root ref such as HEAD or ORIG_HEAD, as modern Git does, so `config` is
    // never read out of the Git directory.
    if name.starts_with("refs/") || is_root_ref(name) {
        candidates.push(name.to_owned());
    }
    candidates.extend([
        format!("refs/{name}"),
        format!("refs/tags/{name}"),
        format!("refs/heads/{name}"),
        format!("refs/remotes/{name}"),
        format!("refs/remotes/{name}/HEAD"),
    ]);
    for candidate in candidates {
        // `refs/remotes/origin` is the directory of origin's refs, not a ref
        // (Git forbids both), and reading it as a file is an I/O error.
        if [repository.git_dir(), repository.common_dir()]
            .iter()
            .any(|root| root.join(&candidate).is_dir())
        {
            continue;
        }
        let found = if candidate == "HEAD" {
            repository.resolve("HEAD")
        } else {
            repository
                .reference(&candidate)
                .map(|reference| reference.target)
        };
        match found {
            Ok(id) => return Ok(Some(id)),
            Err(GitError::NotFound(_)) => {}
            Err(error) => return Err(format!("{name:?} is not a valid revision: {error}")),
        }
    }
    Ok(None)
}

fn is_root_ref(name: &str) -> bool {
    name == "HEAD"
        || (name.ends_with("_HEAD")
            && name
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte == b'_' || byte == b'-'))
}

/// `FETCH_HEAD` lists one fetched tip per line; Git's revision is the first.
fn fetch_head(repository: &Repository) -> Result<ObjectId, String> {
    for directory in [repository.git_dir(), repository.common_dir()] {
        let text = match std::fs::read_to_string(directory.join("FETCH_HEAD")) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.to_string()),
        };
        let first = text
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().next())
            .ok_or("FETCH_HEAD is empty")?;
        let id = ObjectId::from_hex_for(first, repository.hash_kind())
            .map_err(|error| format!("FETCH_HEAD: {error}"))?;
        return present(repository, id, "FETCH_HEAD");
    }
    Err("FETCH_HEAD does not exist; nothing has been fetched".to_owned())
}

fn abbreviated(repository: &Repository, name: &str) -> Result<ObjectId, String> {
    let found = prefix::candidates(repository, name)?;
    match found.as_slice() {
        [] => Err(format!(
            "unknown revision {name:?}: no reference has that name and no object id starts with it"
        )),
        [id] => Ok(*id),
        many => {
            let listed = many
                .iter()
                .take(LISTED)
                .map(|id| {
                    let kind = repository
                        .object(*id)
                        .map_or("unreadable", |object| object.kind.as_str());
                    format!("{id} {kind}")
                })
                .collect::<Vec<_>>()
                .join(", ");
            let more = many.len().saturating_sub(LISTED);
            let more = if more > 0 {
                format!(" and {more} more")
            } else {
                String::new()
            };
            Err(format!(
                "short object id {name:?} is ambiguous; {} objects match: {listed}{more}. \
                 Pass more characters",
                many.len()
            ))
        }
    }
}

pub(super) fn present(
    repository: &Repository,
    id: ObjectId,
    spec: &str,
) -> Result<ObjectId, String> {
    if repository
        .contains_checked(id)
        .map_err(|error| error.to_string())?
    {
        Ok(id)
    } else {
        Err(format!(
            "Git object not found: {id}, named by {spec:?}, is not in this repository's object \
             store (it may lie beyond a shallow clone boundary)"
        ))
    }
}
