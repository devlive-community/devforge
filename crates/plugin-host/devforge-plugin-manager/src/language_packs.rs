//! Reading installed language packs into the form the translation catalog takes.

use std::fs;

use devforge_base::{Error, PluginId, Result};
use devforge_i18n::{PackTarget, parse_messages};
use semver::Version;

use crate::package::check_path;
use crate::snapshot::InstalledPlugin;

/// A language pack with its message files read.
#[derive(Debug, Clone, PartialEq)]
pub struct LanguagePack {
    pub id: PluginId,
    pub version: Version,
    /// BCP 47 tag.
    pub locale: String,
    /// The language's name in itself.
    pub native_name: String,
    pub targets: Vec<PackTarget>,
}

/// Reads the message files of an installed language pack. Fails if the plugin is not a
/// language pack, or if any of its files is missing, outside the plugin or not a message file.
pub fn read_language_pack(plugin: &InstalledPlugin) -> Result<LanguagePack> {
    let id = plugin.manifest.id();
    let Some(decl) = plugin.manifest.language_pack.as_ref() else {
        return Err(Error::new("plugin.language-pack.not-a-pack").with("plugin", id.as_str()));
    };
    let mut targets = Vec::with_capacity(decl.targets.len());
    for target in &decl.targets {
        check_path(&target.file)?;
        let path = plugin.location.join(&target.file);
        let failed = || {
            Error::new("plugin.language-pack.file-invalid")
                .with("plugin", id.as_str())
                .with("file", &*target.file)
        };
        let text = fs::read_to_string(&path).map_err(|e| failed().with("reason", e.to_string()))?;
        let messages = parse_messages(&text).map_err(|e| failed().caused_by(e))?;
        targets.push(PackTarget {
            plugin: target.plugin.clone(),
            version: target.version.clone(),
            messages,
        });
    }
    Ok(LanguagePack {
        id: id.clone(),
        version: plugin.manifest.plugin.version.clone(),
        locale: decl.locale.clone(),
        native_name: decl.native_name.clone(),
        targets,
    })
}

#[cfg(test)]
#[path = "language_packs_test.rs"]
mod tests;
