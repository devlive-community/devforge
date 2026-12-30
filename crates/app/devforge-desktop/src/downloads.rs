//! Downloads as the network settings say: the proxy, extra certificate authorities, mirror
//! rules and the rate limit come from the `network` settings section, read for every download
//! so a change applies to the next one.

use std::path::PathBuf;
use std::sync::Arc;

use devforge_base::{Error, Result};
use devforge_download::{
    DownloadConfig, Downloader, MirrorRule, Mirrors, NetworkConfig, Probe, ProxyConfig,
};
use devforge_protocol::Router;
use serde::Deserialize;
use serde_json::Value;

use crate::settings::{NETWORK, SettingsService};

#[derive(Debug)]
pub struct Downloads {
    settings: Arc<SettingsService>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CheckParams {
    url: String,
}

impl Downloads {
    pub fn new(settings: Arc<SettingsService>) -> Self {
        Self { settings }
    }

    fn value(&self, name: &str) -> Option<Value> {
        self.settings.settings().get(&format!("{NETWORK}.{name}"))
    }

    fn text(&self, name: &str) -> String {
        self.value(name)
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default()
    }

    fn list(&self, name: &str) -> Vec<String> {
        self.value(name)
            .and_then(|v| serde_json::from_value::<Vec<String>>(v).ok())
            .unwrap_or_default()
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    }

    /// The download configuration the settings describe now.
    pub fn config(&self) -> Result<DownloadConfig> {
        let proxy = match self.text("proxyMode").as_str() {
            "environment" => ProxyConfig::Environment,
            "manual" => {
                let url = self.text("proxyUrl").trim().to_string();
                if url.is_empty() {
                    return Err(Error::new("download.proxy-missing"));
                }
                ProxyConfig::Manual {
                    url,
                    no_proxy: self.list("noProxy"),
                }
            }
            _ => ProxyConfig::None,
        };
        let custom: Vec<MirrorRule> = self
            .value("mirrorRules")
            .and_then(|v| serde_json::from_value::<Vec<MirrorRule>>(v).ok())
            .unwrap_or_default();
        if let Some(rule) = custom.iter().find(|r| !is_http(&r.from) || !is_http(&r.to)) {
            return Err(Error::new("download.mirror-invalid")
                .with("from", rule.from.as_str())
                .with("to", rule.to.as_str()));
        }
        let mirrors = Mirrors {
            custom,
            only: self
                .value("mirrorsOnly")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            ..Mirrors::default()
        }
        .with_preset(&self.text("mirror"));
        let rate = self
            .value("rateLimit")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        Ok(DownloadConfig {
            network: NetworkConfig {
                proxy,
                ca_files: self
                    .list("caFiles")
                    .into_iter()
                    .map(PathBuf::from)
                    .collect(),
            },
            mirrors,
            rate_limit: (rate > 0).then(|| rate.saturating_mul(1024)),
            ..DownloadConfig::default()
        })
    }

    /// A downloader for the current settings.
    pub fn downloader(&self) -> Result<Downloader> {
        Downloader::new(self.config()?)
    }

    /// Checks that `url` can be reached with the current settings.
    pub fn check(&self, url: &str) -> Result<Probe> {
        let url = url.trim();
        if !is_http(url) {
            return Err(Error::new("download.url-invalid").with("url", url));
        }
        self.downloader()?.probe(url)
    }

    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let this = Arc::clone(self);
        // Blocks this request's worker for at most the connect and response timeouts.
        router.request("network/check", move |params, _context| {
            let params: CheckParams = crate::sessions::from_value(params)?;
            crate::sessions::to_value(&this.check(&params.url)?)
        })?;
        Ok(())
    }
}

fn is_http(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// What the log of a task tells of what is downloaded for it.
pub(crate) const ASKING: &str = "tasks.line.asking";
pub(crate) const LOADING: &str = "tasks.line.downloading";
pub(crate) const LOADED: &str = "tasks.line.downloaded";

/// `bytes` as people read it.
pub(crate) fn megabytes(bytes: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let size = bytes as f64;
    if size < 1_000_000.0 {
        format!("{:.0} KB", (size / 1_000.0).ceil())
    } else {
        format!("{:.1} MB", size / 1_000_000.0)
    }
}

#[cfg(test)]
#[path = "downloads_test.rs"]
mod tests;
