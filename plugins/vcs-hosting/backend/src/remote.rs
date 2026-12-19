//! Where a repository lives: its remotes' addresses read as a hosting service, a host and the
//! project's path there (`owner/name`, or GitLab's `group/subgroup/name`).

use serde::{Deserialize, Serialize};

/// The hosting services the plugin knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Service {
    GitHub,
    GitLab,
    Gitee,
}

/// A remote's address read apart: the host and the project's path on it, without `.git`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub host: String,
    pub path: String,
}

/// `url` as a host and project path: `https://host/a/b(.git)`, `ssh://user@host:port/a/b`,
/// `git@host:a/b`; `None` for local paths and anything with fewer than two path parts.
pub fn address(url: &str) -> Option<Address> {
    let url = url.trim();
    let (host, path) = if let Some((scheme, rest)) = url.split_once("://") {
        if !matches!(scheme, "http" | "https" | "ssh" | "git" | "git+ssh") {
            return None;
        }
        let (authority, path) = rest.split_once('/')?;
        let host = authority.rsplit('@').next()?;
        // A port, never an IPv6 address: hosting services have names.
        let host = host.split(':').next()?;
        (host, path)
    } else {
        // scp-like: [user@]host:path, where the host has no slash before the colon.
        let (authority, path) = url.split_once(':')?;
        if authority.contains('/') || authority.contains('\\') || path.starts_with("//") {
            return None;
        }
        (authority.rsplit('@').next()?, path)
    };
    let path = path.trim_matches('/');
    let path = path
        .strip_suffix(".git")
        .unwrap_or(path)
        .trim_end_matches('/');
    let host = host.to_ascii_lowercase();
    let parts: Vec<&str> = path.split('/').collect();
    let valid = !host.is_empty()
        && host.contains('.')
        && parts.len() >= 2
        && parts
            .iter()
            .all(|p| !p.is_empty() && *p != "." && *p != "..");
    valid.then(|| Address {
        host,
        path: path.to_string(),
    })
}

/// The service at `host`: GitHub at github.com, Gitee at gitee.com, GitLab at gitlab.com or at
/// the host of `gitlab` (the address of a GitLab of the user's own).
pub fn service_of(host: &str, gitlab: Option<&str>) -> Option<Service> {
    let own = gitlab.and_then(host_of);
    match host {
        "github.com" => Some(Service::GitHub),
        "gitee.com" => Some(Service::Gitee),
        "gitlab.com" => Some(Service::GitLab),
        _ if own.as_deref() == Some(host) => Some(Service::GitLab),
        _ => None,
    }
}

/// The host of an `http(s)` address, lowercase.
pub fn host_of(url: &str) -> Option<String> {
    let rest = url.trim().split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?.split(':').next()?;
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// `text` with everything but unreserved characters percent-encoded, for a path segment or a
/// query value.
pub fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
#[path = "remote_test.rs"]
mod tests;
