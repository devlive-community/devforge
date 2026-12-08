//! Capability checks applied to every import before it reaches [`HostApi`].
//!
//! A plugin reaches only what its granted [`Capabilities`] cover. Denials return
//! `plugin.permission.denied` with the `permission` category and the `target` that was refused,
//! and are logged.

use devforge_base::{Error, PluginId, Result};
use devforge_plugin_manifest::{Access, Capabilities, HostGrant, setting_hosts, url_host};
use devforge_vfs::{Scheme, VfsPath};

use crate::api::HostApi;
use crate::bindings::wit;

fn denied(plugin: &PluginId, permission: &str, target: &str) -> Error {
    tracing::warn!(plugin = %plugin, permission, target, "plugin permission denied");
    Error::new("plugin.permission.denied")
        .with("plugin", plugin.as_str())
        .with("permission", permission)
        .with("target", target)
}

/// The capabilities of one plugin instance.
#[derive(Debug, Clone, Default)]
pub(crate) struct Guard {
    caps: Capabilities,
}

impl Guard {
    pub fn new(caps: Capabilities) -> Self {
        Self { caps }
    }

    /// `path` must lie under a root of a granted fs scope with enough access. An archive entry
    /// is judged by the archive file and is read-only.
    pub fn fs(
        &self,
        api: &dyn HostApi,
        plugin: &PluginId,
        path: &str,
        access: Access,
    ) -> Result<()> {
        let parsed = VfsPath::parse(path)?;
        let (target, in_archive) = match parsed.path().find("!/") {
            Some(index) => (
                VfsPath::new(Scheme::parse(Scheme::FILE)?, &parsed.path()[..index])?,
                true,
            ),
            None => (parsed, false),
        };
        if in_archive && access == Access::ReadWrite {
            return Err(denied(plugin, "fs", path));
        }
        let covered = self
            .caps
            .fs
            .iter()
            .filter(|grant| grant.access.allows(access))
            .any(|grant| {
                api.fs_roots(plugin, &grant.scope)
                    .iter()
                    .any(|root| target.starts_with(root))
            });
        if covered {
            Ok(())
        } else {
            Err(denied(plugin, "fs", path))
        }
    }

    /// The program must be a granted reference; a working directory needs read access.
    pub fn process(
        &self,
        api: &dyn HostApi,
        plugin: &PluginId,
        command: &wit::ProcessCommand,
    ) -> Result<()> {
        let granted = self
            .caps
            .process
            .iter()
            .any(|grant| grant.reference() == command.program);
        if !granted {
            return Err(denied(plugin, "process", &command.program));
        }
        match &command.cwd {
            Some(cwd) => self.fs(api, plugin, cwd, Access::Read),
            None => Ok(()),
        }
    }

    /// The URL must be http(s) to a granted host, literally or through a granted setting.
    pub fn http(&self, api: &dyn HostApi, plugin: &PluginId, url: &str) -> Result<()> {
        let host =
            url_host(url).ok_or_else(|| Error::new("plugin.http.url-invalid").with("url", url))?;
        let granted = self.caps.network.iter().any(|grant| match grant {
            HostGrant::Setting(key) => setting_hosts(api.setting(plugin, key)).contains(&host),
            literal => literal.matches(&host),
        });
        if granted {
            Ok(())
        } else {
            Err(denied(plugin, "network", &host))
        }
    }

    /// Settings that grant network hosts belong to the user: the plugin may not write them.
    pub fn set_setting(&self, plugin: &PluginId, key: &str) -> Result<()> {
        let grants_hosts = self
            .caps
            .network
            .iter()
            .any(|grant| matches!(grant, HostGrant::Setting(granted) if granted == key));
        if grants_hosts {
            Err(denied(plugin, "settings", key))
        } else {
            Ok(())
        }
    }

    pub fn workspace(&self, plugin: &PluginId, write: bool) -> Result<()> {
        let allowed = if write {
            self.caps.has_workspace("model:write")
        } else {
            self.caps.can_read_model()
        };
        if allowed {
            Ok(())
        } else {
            let permission = if write { "model:write" } else { "model:read" };
            Err(denied(plugin, "workspace", permission))
        }
    }

    pub fn secrets(&self, plugin: &PluginId) -> Result<()> {
        if self.caps.secrets {
            Ok(())
        } else {
            Err(denied(plugin, "secrets", "own"))
        }
    }

    pub fn notifications(&self, plugin: &PluginId) -> Result<()> {
        if self.caps.has_ui("notifications") {
            Ok(())
        } else {
            Err(denied(plugin, "ui", "notifications"))
        }
    }
}

#[cfg(test)]
#[path = "permission_test.rs"]
mod tests;
