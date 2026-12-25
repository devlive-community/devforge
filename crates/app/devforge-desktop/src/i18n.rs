//! Translations of the user interface.
//!
//! The shell ships the platform's messages in English; every other language comes from
//! language pack plugins, read from the bundled and the user plugin directories at start. The
//! page asks for the merged messages of a target in the active locale (`i18n/bundle`), so a
//! key a pack does not translate shows in English. The active locale is the one the user
//! chose, or else the closest available match of the system languages; when it changes,
//! every session hears `i18n/changed` and reloads its messages without a restart.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use devforge_base::{Error, PluginId, Result};
use devforge_i18n::{
    Bundle, Coverage, Messages, SOURCE_LOCALE, TranslationCatalog, parse_messages,
};
use devforge_plugin_manager::LanguagePack;
use devforge_protocol::{Endpoint, Router};
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::sessions::{Listeners, from_value, lock, to_value};

/// The platform's id as a translation target.
pub const PLATFORM: &str = "org.devlive.devforge.platform";

/// The platform's messages in the source language, shared with the page.
const PLATFORM_MESSAGES: &str = include_str!("../../../../frontend/app/src/locales/en.json");

/// Sent to every session when the active locale or the installed translations change.
pub const CHANGED: &str = "i18n/changed";

/// A locale the interface can switch to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocaleInfo {
    pub locale: String,
    /// The language's name in itself.
    pub native_name: String,
}

/// What `i18n/state` answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct I18nState {
    /// The locale the interface shows.
    pub locale: String,
    /// The locale the user chose; `None` follows the system.
    pub preference: Option<String>,
    pub available: Vec<LocaleInfo>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BundleParams {
    plugin: PluginId,
    locale: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetLocaleParams {
    locale: Option<String>,
}

#[derive(Debug)]
struct Inner {
    catalog: TranslationCatalog,
    native_names: BTreeMap<String, String>,
    /// The system's preferred languages, most preferred first.
    system: Vec<String>,
    preference: Option<String>,
}

#[derive(Debug)]
pub struct Translations {
    inner: Mutex<Inner>,
    listeners: Listeners,
}

impl Translations {
    /// The platform's English messages, for a system preferring `system` (BCP 47 tags).
    pub fn new(system: Vec<String>) -> Result<Self> {
        let mut catalog = TranslationCatalog::new();
        let platform = PluginId::parse(PLATFORM)?;
        let version = Version::parse(env!("CARGO_PKG_VERSION"))
            .map_err(|e| Error::new("i18n.version.invalid").with("reason", e.to_string()))?;
        catalog.add_target(platform, version, parse_messages(PLATFORM_MESSAGES)?);
        let native_names = BTreeMap::from([(SOURCE_LOCALE.to_string(), "English".to_string())]);
        Ok(Self {
            inner: Mutex::new(Inner {
                catalog,
                native_names,
                system,
                preference: None,
            }),
            listeners: Listeners::default(),
        })
    }

    /// Installs or replaces a language pack.
    pub fn add_pack(&self, pack: LanguagePack) {
        {
            let mut inner = lock(&self.inner);
            inner
                .native_names
                .insert(pack.locale.clone(), pack.native_name);
            inner
                .catalog
                .add_pack(pack.id, pack.version, &pack.locale, pack.targets);
        }
        self.changed();
    }

    /// Registers a plugin's own messages: English, and any other locales it ships itself.
    pub fn add_plugin(
        &self,
        plugin: PluginId,
        version: Version,
        source: Messages,
        locales: Vec<(String, Messages)>,
    ) {
        {
            let mut inner = lock(&self.inner);
            for (locale, messages) in locales {
                inner
                    .catalog
                    .add_plugin_locale(plugin.clone(), &locale, messages);
            }
            inner.catalog.add_target(plugin, version, source);
        }
        self.changed();
    }

    /// Forgets a plugin's messages, or the language pack it is.
    pub fn remove_plugin(&self, plugin: &PluginId) {
        {
            let mut inner = lock(&self.inner);
            inner.catalog.remove_target(plugin);
            inner.catalog.remove_pack(plugin);
        }
        self.changed();
    }

    pub fn state(&self) -> I18nState {
        let inner = lock(&self.inner);
        let available = inner.catalog.locales();
        let locale = match &inner.preference {
            Some(chosen) if available.contains(chosen) => chosen.clone(),
            _ => negotiate(&inner.system, &available),
        };
        I18nState {
            locale,
            preference: inner.preference.clone(),
            available: available
                .into_iter()
                .map(|locale| LocaleInfo {
                    native_name: inner
                        .native_names
                        .get(&locale)
                        .cloned()
                        .unwrap_or_else(|| locale.clone()),
                    locale,
                })
                .collect(),
        }
    }

    /// Calls `observer` whenever the locale or the installed translations change.
    pub fn observe(&self, observer: impl Fn() + Send + Sync + 'static) {
        self.listeners.observe(observer);
    }

    /// The messages of `plugin` in the active locale.
    pub fn messages(&self, plugin: &PluginId) -> BTreeMap<String, String> {
        let locale = self.state().locale;
        self.bundle(plugin, &locale).messages
    }

    pub fn bundle(&self, plugin: &PluginId, locale: &str) -> Bundle {
        lock(&self.inner).catalog.bundle(plugin, locale)
    }

    /// How completely the installed packs translate each target into `locale`.
    pub fn coverage(&self, locale: &str) -> Vec<Coverage> {
        lock(&self.inner).catalog.coverage(locale)
    }

    /// Chooses the interface locale; `None` follows the system again.
    pub fn set_preference(&self, locale: Option<String>) -> Result<I18nState> {
        {
            let mut inner = lock(&self.inner);
            if let Some(locale) = &locale
                && !inner.catalog.locales().contains(locale)
            {
                return Err(Error::new("i18n.locale.unavailable").with("locale", &**locale));
            }
            inner.preference = locale;
        }
        self.changed();
        Ok(self.state())
    }

    /// Follows the setting `appearance.language`: a locale, or `None` (`system`) for the
    /// system's. A locale no pack provides (yet, or any more) shows the system's until one does.
    pub fn prefer(&self, locale: Option<String>) {
        {
            let mut inner = lock(&self.inner);
            if inner.preference == locale {
                return;
            }
            inner.preference = locale;
        }
        self.changed();
    }

    /// Tells the session behind `endpoint` about future changes.
    pub fn listen(&self, endpoint: Endpoint) {
        self.listeners.listen(endpoint);
    }

    fn changed(&self) {
        self.listeners.notify(CHANGED, Value::Null);
    }

    /// Adds the `i18n/*` methods to `router`.
    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let this = Arc::clone(self);
        router.request("i18n/state", move |_params, _context| {
            to_value(&this.state())
        })?;
        let this = Arc::clone(self);
        router.request("i18n/bundle", move |params, _context| {
            let params: BundleParams = from_value(params)?;
            to_value(&this.bundle(&params.plugin, &params.locale))
        })?;
        let this = Arc::clone(self);
        router.request("i18n/setLocale", move |params, _context| {
            let params: SetLocaleParams = from_value(params)?;
            to_value(&this.set_preference(params.locale)?)
        })?;
        Ok(())
    }
}

/// The best of `available` for a user who prefers `wanted` (most preferred first): an exact
/// match, else the same language (for Chinese, also the same script), else English.
pub fn negotiate(wanted: &[String], available: &[String]) -> String {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    for tag in wanted {
        if let Some(found) = available.iter().find(|locale| same(locale, tag)) {
            return found.clone();
        }
        let wanted = Tag::parse(tag);
        let close: Vec<&String> = available
            .iter()
            .filter(|locale| wanted.close_to(&Tag::parse(locale)))
            .collect();
        let best = close
            .iter()
            .find(|locale| wanted.region.is_some() && Tag::parse(locale).region == wanted.region)
            .or_else(|| close.first());
        if let Some(found) = best {
            return (*found).clone();
        }
    }
    SOURCE_LOCALE.to_string()
}

/// The parts of a BCP 47 tag that matter for choosing a translation.
#[derive(Debug, PartialEq, Eq)]
struct Tag {
    language: String,
    script: Option<String>,
    region: Option<String>,
}

impl Tag {
    fn parse(tag: &str) -> Self {
        let mut parts = tag.split(['-', '_']);
        let language = parts.next().unwrap_or_default().to_ascii_lowercase();
        let (mut script, mut region) = (None, None);
        for part in parts {
            if part.len() == 4 && part.chars().all(|c| c.is_ascii_alphabetic()) {
                script = Some(part.to_ascii_lowercase());
            } else if (part.len() == 2 && part.chars().all(|c| c.is_ascii_alphabetic()))
                || (part.len() == 3 && part.chars().all(|c| c.is_ascii_digit()))
            {
                region = Some(part.to_ascii_uppercase());
            }
        }
        Self {
            language,
            script,
            region,
        }
    }

    /// The script, where it decides readability: Chinese is written in two.
    fn writing(&self) -> Option<&str> {
        if self.language != "zh" {
            return None;
        }
        match (self.script.as_deref(), self.region.as_deref()) {
            (Some("hant"), _) | (None, Some("TW" | "HK" | "MO")) => Some("hant"),
            _ => Some("hans"),
        }
    }

    fn close_to(&self, other: &Self) -> bool {
        self.language == other.language && self.writing() == other.writing()
    }
}

/// The system's preferred languages, most preferred first.
#[cfg_attr(not(feature = "shell"), allow(dead_code))]
pub fn system_locales() -> Vec<String> {
    sys_locale::get_locales().collect()
}

#[cfg(test)]
#[path = "i18n_test.rs"]
mod tests;
