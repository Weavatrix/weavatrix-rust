//! What `git_fetch` accepts as a url and a ref, and the identity a url maps to
//! in the cache. Nothing here touches the disk beyond resolving a local path.

use super::cache::{path_text, plain_path};
use std::path::Path;

const SCHEMES: &[&str] = &["https://", "http://", "ssh://", "git://", "file://"];

pub(super) fn accept_url(raw: &str) -> Result<String, String> {
    let url = raw.trim();
    if url.is_empty() || url.len() > 2048 {
        return Err("url must be 1 to 2048 characters".to_owned());
    }
    if url.chars().any(|c| c.is_control() || c.is_whitespace()) || url.starts_with('-') {
        return Err("url must not contain whitespace or start with '-'".to_owned());
    }
    if let Some((scheme, rest)) = scheme_rest(url) {
        check_remote(scheme, rest)?;
        return Ok(url.to_owned());
    }
    if url.contains('@') {
        if !scp_style(url) {
            return Err("url must not embed credentials".to_owned());
        }
        return Ok(url.to_owned());
    }
    let path = Path::new(url);
    if !path.is_absolute() {
        return Err(
            "url must be an https, ssh, git, or file remote, or an absolute local path".to_owned(),
        );
    }
    if !path.exists() {
        return Err(format!("local url does not exist: {url}"));
    }
    Ok(url.to_owned())
}

pub(super) fn accept_ref(raw: &str) -> Result<String, String> {
    let bad_edge = raw.is_empty()
        || raw.len() > 256
        || raw.starts_with('-')
        || raw.starts_with('/')
        || raw.ends_with('/')
        || raw.ends_with('.');
    let bad_seq =
        raw.contains("..") || raw.contains("//") || raw.contains("@{") || raw.contains(".lock");
    let bad_char = raw
        .chars()
        .any(|c| !c.is_ascii_alphanumeric() && !matches!(c, '/' | '_' | '.' | '-' | '+'));
    if bad_edge || bad_seq || bad_char {
        return Err("ref must be a branch, tag, or commit".to_owned());
    }
    Ok(raw.to_owned())
}

fn scheme_rest(url: &str) -> Option<(&str, &str)> {
    SCHEMES
        .iter()
        .find_map(|scheme| url.strip_prefix(scheme).map(|rest| (*scheme, rest)))
}

fn check_remote(scheme: &str, rest: &str) -> Result<(), String> {
    let authority = rest.split(['/', '?']).next().unwrap_or("");
    if authority.is_empty() && !scheme.starts_with("file") {
        return Err("url is missing a host".to_owned());
    }
    let Some((info, host)) = authority.rsplit_once('@') else {
        return Ok(());
    };
    if host.is_empty() || info.is_empty() {
        return Err("url is missing a host".to_owned());
    }
    let embeds_secret = scheme.starts_with("https")
        || scheme.starts_with("http")
        || scheme.starts_with("file")
        || info.contains(':');
    if embeds_secret {
        return Err("url must not embed credentials".to_owned());
    }
    Ok(())
}

fn scp_style(url: &str) -> bool {
    let Some((user, rest)) = url.split_once('@') else {
        return false;
    };
    if user.is_empty() || user.contains(':') || rest.contains('@') {
        return false;
    }
    let Some((host, path)) = rest.split_once(':') else {
        return false;
    };
    !host.is_empty() && !host.contains('/') && !path.is_empty()
}

pub(super) fn identity(url: &str) -> Result<String, String> {
    if scheme_rest(url).is_some() || scp_style(url) {
        return Ok(remote_identity(url));
    }
    let canonical = Path::new(url)
        .canonicalize()
        .map_err(|error| format!("cannot resolve local url: {error}"))?;
    let mut text = path_text(&plain_path(&canonical));
    if cfg!(windows) {
        text = text.to_ascii_lowercase();
    }
    Ok(text)
}

fn remote_identity(url: &str) -> String {
    let mut value = url.trim_end_matches('/').to_owned();
    if let Some(stripped) = value.strip_suffix(".git")
        && !stripped.is_empty()
        && !stripped.ends_with(':')
        && !stripped.ends_with('/')
    {
        value = stripped.to_owned();
    }
    value
}

#[cfg(test)]
mod tests {
    use super::{accept_ref, accept_url, identity};

    #[test]
    fn remote_urls_share_a_git_suffix_and_refuse_credentials() {
        let plain = accept_url("https://github.com/org/repo").unwrap();
        let suffixed = accept_url("https://github.com/org/repo.git/").unwrap();
        assert_eq!(identity(&plain).unwrap(), identity(&suffixed).unwrap());
        assert!(accept_url("https://token@github.com/org/repo").is_err());
        assert!(accept_url("https://user:token@github.com/org/repo").is_err());
        assert!(accept_url("ssh://git:secret@github.com/org/repo").is_err());
        assert!(accept_url("-https://github.com/org/repo").is_err());
        assert!(accept_url("ssh://git@github.com/org/repo.git").is_ok());
        assert!(accept_url("git@github.com:org/repo.git").is_ok());
        assert!(accept_ref("main").is_ok());
        assert!(accept_ref("refs/tags/v1.2.3").is_ok());
        assert!(accept_ref("--upload-pack=touch").is_err());
        assert!(accept_ref("main:refs/heads/main").is_err());
        assert!(accept_ref("HEAD~1").is_err());
    }
}
