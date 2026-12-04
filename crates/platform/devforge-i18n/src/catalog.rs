//! The layered catalog.

use std::collections::BTreeMap;

use devforge_base::PluginId;
use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};

use crate::messages::{Messages, placeholders};

/// The language every plugin ships.
pub const SOURCE_LOCALE: &str = "en";

/// Translations a language pack provides for one target.
#[derive(Debug, Clone, PartialEq)]
pub struct PackTarget {
    pub plugin: PluginId,
    pub version: VersionReq,
    pub messages: Messages,
}

#[derive(Debug, Clone)]
struct Pack {
    id: PluginId,
    version: Version,
    locale: String,
    targets: Vec<PackTarget>,
}

/// Where a message came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Source {
    User,
    LanguagePack { id: PluginId },
    Plugin,
    SourceLanguage,
}

/// Merged messages of one target in one locale.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bundle {
    pub messages: BTreeMap<String, String>,
    /// Keys shown in the source language because no translation exists.
    pub untranslated: Vec<String>,
}

/// Translation coverage of one target by the active layers of a locale.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Coverage {
    pub plugin: PluginId,
    pub total: usize,
    pub translated: usize,
    /// Keys whose translation uses different arguments than the source.
    pub mismatched: Vec<String>,
}

#[derive(Debug, Default)]
pub struct TranslationCatalog {
    /// Source-language messages per target.
    sources: BTreeMap<PluginId, Messages>,
    /// A target's own files for other locales.
    plugin_locales: BTreeMap<(PluginId, String), Messages>,
    packs: Vec<Pack>,
    /// Language packs the user ranked first, per locale.
    preferred: BTreeMap<String, Vec<PluginId>>,
    overrides: BTreeMap<(PluginId, String), Messages>,
    /// Installed version of each target, for pack version ranges.
    versions: BTreeMap<PluginId, Version>,
}

impl TranslationCatalog {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a target (the platform or a plugin) with its source messages.
    pub fn add_target(&mut self, plugin: PluginId, version: Version, source: Messages) {
        self.versions.insert(plugin.clone(), version);
        self.sources.insert(plugin, source);
    }

    /// Removes a target and its own locale files; language packs stay installed.
    pub fn remove_target(&mut self, plugin: &PluginId) {
        self.versions.remove(plugin);
        self.sources.remove(plugin);
        self.plugin_locales.retain(|(id, _), _| id != plugin);
    }

    pub fn add_plugin_locale(&mut self, plugin: PluginId, locale: &str, messages: Messages) {
        self.plugin_locales
            .insert((plugin, locale.to_string()), messages);
    }

    /// Installs or replaces a language pack.
    pub fn add_pack(
        &mut self,
        id: PluginId,
        version: Version,
        locale: &str,
        targets: Vec<PackTarget>,
    ) {
        self.remove_pack(&id);
        self.packs.push(Pack {
            id,
            version,
            locale: locale.to_string(),
            targets,
        });
    }

    pub fn remove_pack(&mut self, id: &PluginId) {
        self.packs.retain(|pack| &pack.id != id);
    }

    pub fn set_preferred(&mut self, locale: &str, packs: Vec<PluginId>) {
        self.preferred.insert(locale.to_string(), packs);
    }

    pub fn set_override(&mut self, plugin: PluginId, locale: &str, messages: Messages) {
        self.overrides
            .insert((plugin, locale.to_string()), messages);
    }

    /// Locales the UI can switch to: the source language and every installed pack's locale.
    pub fn locales(&self) -> Vec<String> {
        let mut locales: Vec<String> = std::iter::once(SOURCE_LOCALE.to_string())
            .chain(self.packs.iter().map(|pack| pack.locale.clone()))
            .collect();
        locales.sort();
        locales.dedup();
        locales
    }

    /// `zh-Hans-CN` → [`zh-Hans-CN`, `zh-Hans`, `zh`].
    fn chain(locale: &str) -> Vec<String> {
        let parts: Vec<&str> = locale.split('-').collect();
        (1..=parts.len())
            .rev()
            .map(|n| parts[..n].join("-"))
            .collect()
    }

    /// Layers for `plugin` in `locale`, highest priority first.
    fn layers(&self, plugin: &PluginId, locale: &str) -> Vec<(Source, &Messages)> {
        let mut layers = Vec::new();
        let version = self.versions.get(plugin);
        for tag in Self::chain(locale) {
            if let Some(messages) = self.overrides.get(&(plugin.clone(), tag.clone())) {
                layers.push((Source::User, messages));
            }
            let mut packs: Vec<&Pack> = self.packs.iter().filter(|p| p.locale == tag).collect();
            let preferred = self.preferred.get(&tag);
            let rank = |pack: &Pack| {
                preferred
                    .and_then(|list| list.iter().position(|id| id == &pack.id))
                    .unwrap_or(usize::MAX)
            };
            packs.sort_by(|a, b| {
                rank(a)
                    .cmp(&rank(b))
                    .then_with(|| b.version.cmp(&a.version))
            });
            for pack in packs {
                for target in pack.targets.iter().filter(|t| &t.plugin == plugin) {
                    if version.is_some_and(|v| target.version.matches(v)) {
                        layers.push((
                            Source::LanguagePack {
                                id: pack.id.clone(),
                            },
                            &target.messages,
                        ));
                    }
                }
            }
            if let Some(messages) = self.plugin_locales.get(&(plugin.clone(), tag)) {
                layers.push((Source::Plugin, messages));
            }
        }
        layers
    }

    /// The merged messages of `plugin` for `locale`. Only keys of the source language are
    /// served; anything else in a translation is stale and ignored.
    pub fn bundle(&self, plugin: &PluginId, locale: &str) -> Bundle {
        let Some(source) = self.sources.get(plugin) else {
            return Bundle::default();
        };
        let layers = if locale == SOURCE_LOCALE {
            Vec::new()
        } else {
            self.layers(plugin, locale)
        };
        let mut bundle = Bundle::default();
        for (key, original) in source {
            match layers.iter().find_map(|(_, messages)| messages.get(key)) {
                Some(text) => {
                    bundle.messages.insert(key.clone(), text.clone());
                }
                None => {
                    bundle.messages.insert(key.clone(), original.clone());
                    if locale != SOURCE_LOCALE {
                        bundle.untranslated.push(key.clone());
                    }
                }
            }
        }
        bundle
    }

    /// Where the text of `key` comes from in `locale`.
    pub fn source_of(&self, plugin: &PluginId, locale: &str, key: &str) -> Option<Source> {
        self.sources.get(plugin)?.get(key)?;
        if locale != SOURCE_LOCALE
            && let Some((origin, _)) = self
                .layers(plugin, locale)
                .into_iter()
                .find(|(_, messages)| messages.contains_key(key))
        {
            return Some(origin);
        }
        Some(Source::SourceLanguage)
    }

    /// Coverage of every target in `locale`.
    pub fn coverage(&self, locale: &str) -> Vec<Coverage> {
        self.sources
            .iter()
            .map(|(plugin, source)| {
                let layers = self.layers(plugin, locale);
                let mut translated = 0;
                let mut mismatched = Vec::new();
                for (key, original) in source {
                    if let Some(text) = layers.iter().find_map(|(_, messages)| messages.get(key)) {
                        translated += 1;
                        if placeholders(text) != placeholders(original) {
                            mismatched.push(key.clone());
                        }
                    }
                }
                Coverage {
                    plugin: plugin.clone(),
                    total: source.len(),
                    translated,
                    mismatched,
                }
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "catalog_test.rs"]
mod tests;
