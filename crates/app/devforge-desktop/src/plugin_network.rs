//! Plugins reading from the network as the user set it up: a capability every plugin has,
//! knowing nothing of what the plugins do.
//!
//! A process plugin asks with `net/fetch` (`{url, maxBytes?}`) and gets
//! `{status, contentType, text}`. The request goes through the network settings (proxy, extra
//! certificate authorities; no mirrors), and only to hosts the plugin's manifest grants under
//! `[permissions] network`: literally, as `*.domain`, or through a setting it names
//! (`@settings:<key>`).
//!
//! Errors: `net.url-invalid` (`url`), `net.denied` (`plugin`, `host`), `net.limit-invalid`
//! (`limit`), and the downloader's `download.*` codes.

use std::sync::Arc;

use devforge_base::{Error, PluginId, Result};
use devforge_plugin_manifest::{HostGrant, setting_hosts, url_host};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::downloads::Downloads;
use crate::settings::SettingsService;

/// How much a response may hold unless the call says otherwise.
pub const DEFAULT_LIMIT: u64 = 4 << 20;
/// The most a call may ask for.
pub const MAX_LIMIT: u64 = 32 << 20;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FetchParams {
    url: String,
    #[serde(default)]
    max_bytes: Option<u64>,
}

#[derive(Debug)]
pub struct PluginNetwork {
    downloads: Arc<Downloads>,
    settings: Arc<SettingsService>,
}

impl PluginNetwork {
    pub fn new(downloads: Arc<Downloads>, settings: Arc<SettingsService>) -> Self {
        Self {
            downloads,
            settings,
        }
    }

    /// Fails unless `grants` (the plugin's `network` permissions) cover `url`'s host.
    pub fn check(&self, plugin: &PluginId, grants: &[String], url: &str) -> Result<()> {
        let host = url_host(url).ok_or_else(|| Error::new("net.url-invalid").with("url", url))?;
        let granted = grants
            .iter()
            .filter_map(|grant| HostGrant::parse(grant))
            .any(|grant| match grant {
                HostGrant::Setting(key) => {
                    setting_hosts(self.settings.settings().get(&key)).contains(&host)
                }
                literal => literal.matches(&host),
            });
        if granted {
            Ok(())
        } else {
            Err(Error::new("net.denied")
                .with("plugin", plugin.as_str())
                .with("host", host))
        }
    }

    /// Answers a plugin's `net/fetch`; `grants` are its `network` permissions.
    pub fn fetch(&self, plugin: &PluginId, grants: &[String], params: Value) -> Result<Value> {
        let params: FetchParams = crate::sessions::from_value(params)?;
        let limit = params.max_bytes.unwrap_or(DEFAULT_LIMIT);
        if limit == 0 || limit > MAX_LIMIT {
            return Err(Error::new("net.limit-invalid").with("limit", limit));
        }
        self.check(plugin, grants, &params.url)?;
        let read = self
            .downloads
            .downloader()?
            .read_small(&params.url, limit)?;
        Ok(json!({
            "status": read.status,
            "contentType": read.content_type,
            "text": String::from_utf8_lossy(&read.body),
        }))
    }
}

#[cfg(test)]
#[path = "plugin_network_test.rs"]
mod tests;
