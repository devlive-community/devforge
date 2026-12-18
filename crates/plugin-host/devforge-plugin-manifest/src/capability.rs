//! Typed form of the `[permissions]` table: what a plugin may reach once its permissions are
//! granted. The validator reports entries that do not parse; hosts enforce the parsed ones.

use std::collections::BTreeSet;

use serde_json::Value;

use crate::model::Permissions;

/// Read-only or read-write access.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Access {
    Read,
    ReadWrite,
}

impl Access {
    fn parse(text: &str) -> Option<Self> {
        match text {
            "r" => Some(Self::Read),
            "rw" => Some(Self::ReadWrite),
            _ => None,
        }
    }

    /// True when this access covers a request for `needed`.
    pub fn allows(self, needed: Access) -> bool {
        self == Self::ReadWrite || needed == Self::Read
    }
}

/// A file area. The host maps each scope to concrete roots.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FsScope {
    /// Roots of the open projects.
    Project,
    /// The plugin's temporary directory.
    Temp,
    /// The plugin's own data directory.
    PluginData,
    /// A path under the user's home, written `~` or `~/…` without `.`/`..` segments.
    User(String),
}

/// `project|temp|plugin-data:<r|rw>` or `user:~/…:<r|rw>`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FsGrant {
    pub scope: FsScope,
    pub access: Access,
}

impl FsGrant {
    pub fn parse(entry: &str) -> Option<Self> {
        let (scope, access) = match entry.split(':').collect::<Vec<_>>().as_slice() {
            ["project", mode] => (FsScope::Project, *mode),
            ["temp", mode] => (FsScope::Temp, *mode),
            ["plugin-data", mode] => (FsScope::PluginData, *mode),
            ["user", path, mode] if valid_user_path(path) => {
                (FsScope::User((*path).to_string()), *mode)
            }
            _ => return None,
        };
        Some(Self {
            scope,
            access: Access::parse(access)?,
        })
    }
}

fn valid_user_path(path: &str) -> bool {
    let Some(rest) = path.strip_prefix('~') else {
        return false;
    };
    rest.is_empty()
        || rest.strip_prefix('/').is_some_and(|rest| {
            rest.split('/')
                .all(|segment| !matches!(segment, "" | "." | ".."))
        })
}

/// An executable the plugin may start: `@toolchain:<name>`, `@plugin:<path in package>`, or
/// `@shell`, the user's own shell in a pseudo terminal the platform runs (what the user types
/// there runs with the user's rights, so it is shown when the plugin is installed).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProcessGrant {
    Toolchain(String),
    Plugin(String),
    Shell,
}

impl ProcessGrant {
    pub fn parse(entry: &str) -> Option<Self> {
        if entry == "@shell" {
            return Some(Self::Shell);
        }
        let valid = |rest: &str| !rest.is_empty() && !rest.contains("..");
        if let Some(name) = entry.strip_prefix("@toolchain:") {
            return valid(name).then(|| Self::Toolchain(name.to_string()));
        }
        let path = entry.strip_prefix("@plugin:")?;
        valid(path).then(|| Self::Plugin(path.to_string()))
    }

    /// The reference plugins pass as the program, e.g. `@toolchain:maven`.
    pub fn reference(&self) -> String {
        match self {
            Self::Toolchain(name) => format!("@toolchain:{name}"),
            Self::Plugin(path) => format!("@plugin:{path}"),
            Self::Shell => "@shell".to_string(),
        }
    }
}

/// A host the plugin may contact.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HostGrant {
    /// Exactly this host (lowercase).
    Exact(String),
    /// Any subdomain of this domain (`*.example.com`), not the domain itself.
    Subdomains(String),
    /// The hosts named by a setting (`@settings:<key>`), resolved at call time.
    Setting(String),
    /// Every host (`*`): for a plugin that sends the requests the user writes, such as an HTTP
    /// client.
    Any,
}

impl HostGrant {
    pub fn parse(entry: &str) -> Option<Self> {
        if entry == "*" {
            return Some(Self::Any);
        }
        if let Some(key) = entry.strip_prefix("@settings:") {
            return (!key.is_empty()).then(|| Self::Setting(key.to_string()));
        }
        let (host, wildcard) = match entry.strip_prefix("*.") {
            Some(host) => (host, true),
            None => (entry, false),
        };
        let valid = !host.is_empty()
            && host.contains('.')
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'));
        if !valid {
            return None;
        }
        let host = host.to_ascii_lowercase();
        Some(if wildcard {
            Self::Subdomains(host)
        } else {
            Self::Exact(host)
        })
    }

    /// Whether a literal grant covers `host` (lowercase). Setting grants never match here.
    pub fn matches(&self, host: &str) -> bool {
        match self {
            Self::Exact(granted) => granted == host,
            Self::Subdomains(domain) => host
                .strip_suffix(domain.as_str())
                .is_some_and(|prefix| prefix.len() > 1 && prefix.ends_with('.')),
            Self::Setting(_) => false,
            Self::Any => true,
        }
    }
}

/// The lowercase host of an `http`/`https` URL, `None` for anything else. Backslashes end the
/// authority as HTTP clients treat them like `/`.
pub fn url_host(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    if !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") {
        return None;
    }
    let authority = rest.split(['/', '\\', '?', '#']).next()?;
    let authority = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    host_of(authority)
}

/// The host of `host[:port]` or `[ipv6]:port`, validated and lowercased.
fn host_of(authority: &str) -> Option<String> {
    let host = match authority.strip_prefix('[') {
        Some(rest) => {
            let (ip, _) = rest.split_once(']')?;
            return (!ip.is_empty() && ip.chars().all(|c| c.is_ascii_hexdigit() || c == ':'))
                .then(|| format!("[{}]", ip.to_ascii_lowercase()));
        }
        None => authority.split(':').next()?,
    };
    let host = host.trim_end_matches('.');
    let valid = !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'));
    valid.then(|| host.to_ascii_lowercase())
}

/// Hosts named by a setting value: a string or a list of strings, each a URL or a host.
pub fn setting_hosts(value: Option<Value>) -> Vec<String> {
    let entries = match value {
        Some(Value::String(text)) => vec![text],
        Some(Value::Array(items)) => items
            .into_iter()
            .filter_map(|item| match item {
                Value::String(text) => Some(text),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    entries
        .iter()
        .filter_map(|entry| {
            if entry.contains("://") {
                url_host(entry)
            } else {
                host_of(entry.trim())
            }
        })
        .collect()
}

pub const WORKSPACE_PERMISSIONS: &[&str] = &[
    "model:read",
    "model:write",
    "documents:read",
    "documents:write",
    "index:read",
    "vcs:read",
];

pub const UI_PERMISSIONS: &[&str] = &[
    "toolwindow",
    "notifications",
    "editor",
    "statusbar",
    "dialogs",
    "settings",
    "ui-module",
    "webview",
];

/// Everything a plugin may reach. Built from granted permissions; invalid entries are left
/// out, so an unparsable entry grants nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub fs: Vec<FsGrant>,
    pub process: BTreeSet<ProcessGrant>,
    pub network: Vec<HostGrant>,
    pub workspace: BTreeSet<String>,
    pub ui: BTreeSet<String>,
    /// The plugin's own secrets namespace.
    pub secrets: bool,
}

impl Capabilities {
    /// Nothing at all: the default for plugins whose permissions are not granted.
    pub fn none() -> Self {
        Self::default()
    }

    pub fn from_permissions(permissions: &Permissions) -> Self {
        let known = |list: &[&str], entries: &[String]| {
            entries
                .iter()
                .filter(|entry| list.contains(&entry.as_str()))
                .cloned()
                .collect()
        };
        Self {
            fs: permissions
                .fs
                .iter()
                .filter_map(|e| FsGrant::parse(e))
                .collect(),
            process: permissions
                .process
                .iter()
                .filter_map(|e| ProcessGrant::parse(e))
                .collect(),
            network: permissions
                .network
                .iter()
                .filter_map(|e| HostGrant::parse(e))
                .collect(),
            workspace: known(WORKSPACE_PERMISSIONS, &permissions.workspace),
            ui: known(UI_PERMISSIONS, &permissions.ui),
            secrets: permissions.secrets.iter().any(|e| e == "own"),
        }
    }

    pub fn has_workspace(&self, permission: &str) -> bool {
        self.workspace.contains(permission)
    }

    pub fn has_ui(&self, permission: &str) -> bool {
        self.ui.contains(permission)
    }

    /// Reading the model is allowed with either model permission.
    pub fn can_read_model(&self) -> bool {
        self.has_workspace("model:read") || self.has_workspace("model:write")
    }
}

#[cfg(test)]
#[path = "capability_test.rs"]
mod tests;
