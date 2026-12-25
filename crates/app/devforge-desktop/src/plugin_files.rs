//! Files plugins hand to the page: UI modules and their resources, served over the
//! `devforge-plugin` scheme as `<plugin id>/<path>`. Only files under a contributing plugin's
//! `ui/` folder are served, so nothing else in a package (code, data) reaches the page.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::RwLock;

use devforge_base::{Error, PluginId, Result};
use devforge_plugin_manager::check_path;

/// The scheme the page loads plugin files from.
#[cfg_attr(not(feature = "shell"), allow(dead_code))]
pub const SCHEME: &str = "devforge-plugin";

/// The folder of a plugin package the page may read.
const UI_DIR: &str = "ui/";

#[derive(Debug, Default)]
pub struct PluginFiles {
    roots: RwLock<BTreeMap<PluginId, PathBuf>>,
}

/// A file to serve and its media type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Served {
    pub file: PathBuf,
    pub mime: &'static str,
    /// The content security policy of a page: plugin pages run in a sandboxed frame and may
    /// load only their own plugin's files, with no network.
    pub policy: Option<&'static str>,
}

/// What a plugin page may load: its own scripts, styles, images and fonts, nothing else.
pub const PAGE_POLICY: &str = "default-src 'none'; \
    script-src 'self' 'unsafe-inline' devforge-plugin: http://devforge-plugin.localhost; \
    style-src 'self' 'unsafe-inline' devforge-plugin: http://devforge-plugin.localhost; \
    img-src 'self' data: blob: devforge-plugin: http://devforge-plugin.localhost; \
    font-src 'self' devforge-plugin: http://devforge-plugin.localhost; \
    form-action 'none'; base-uri 'none'";

fn mime(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or_default() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript",
        "css" => "text/css",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "webp" => "image/webp",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

impl PluginFiles {
    pub fn new() -> Self {
        Self::default()
    }

    /// Serves the `ui/` folder of `plugin`, unpacked at `location`.
    pub fn add(&self, plugin: PluginId, location: PathBuf) {
        self.roots
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .insert(plugin, location);
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        self.roots
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .remove(plugin);
    }

    /// The file for a request path `<plugin id>/<path>` (already percent-decoded).
    pub fn resolve(&self, request: &str) -> Result<Served> {
        let request = request.trim_start_matches('/');
        let not_found = || Error::new("plugin.file.not-found").with("path", request);
        let (plugin, path) = request.split_once('/').ok_or_else(not_found)?;
        let path = path.split(['?', '#']).next().unwrap_or_default();
        check_path(path)?;
        if !path.starts_with(UI_DIR) {
            return Err(Error::new("plugin.file.forbidden").with("path", request));
        }
        let plugin = PluginId::parse(plugin).map_err(|_| not_found())?;
        let root = self
            .roots
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .get(&plugin)
            .cloned()
            .ok_or_else(not_found)?;
        let file = root.join(path);
        if !file.is_file() {
            return Err(not_found());
        }
        let mime = mime(path);
        Ok(Served {
            file,
            mime,
            policy: mime.starts_with("text/html").then_some(PAGE_POLICY),
        })
    }
}

/// Percent-decodes a URL path.
#[cfg_attr(not(feature = "shell"), allow(dead_code))]
pub fn decode_path(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(byte) = u8::from_str_radix(&path[i + 1..i + 3], 16)
        {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
#[path = "plugin_files_test.rs"]
mod tests;
