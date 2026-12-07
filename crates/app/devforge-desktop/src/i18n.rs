//! Translations of the user interface.
//!
//! The shell ships the platform's messages in English; every other language comes from
//! language pack plugins, read from the bundled and the user plugin directories at start. The
//! page asks for the merged messages of a target in the active locale (`i18n/bundle`), so a
//! key a pack does not translate shows in English. The active locale is the one the user
//! chose, or else the closest available match of the system languages; when it changes,
//! every session hears `i18n/changed` and reloads its messages without a restart.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

use devforge_base::{Error, PluginId, Result};
use devforge_i18n::{Bundle, Coverage, SOURCE_LOCALE, TranslationCatalog, parse_messages};
use devforge_plugin_manager::{LanguagePack, PluginDirs, read_language_pack, scan_installed};
use devforge_protocol::{Endpoint, Message, Router};
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::Value;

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
    /// Sessions to tell about changes; closed ones are dropped on the next change.
    listeners: Mutex<Vec<Endpoint>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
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
            listeners: Mutex::new(Vec::new()),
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

    /// Reads every language pack under `dirs`. A plugin that cannot be read is skipped and
    /// returned, so one broken pack never hides the others.
    pub fn load_packs(&self, dirs: &PluginDirs) -> Vec<Error> {
        let installed = match scan_installed(dirs) {
            Ok(installed) => installed,
            Err(error) => return vec![error],
        };
        let mut problems = installed.problems;
        for plugin in installed
            .plugins
            .iter()
            .filter(|p| p.manifest.is_language_pack())
        {
            match read_language_pack(plugin) {
                Ok(pack) => self.add_pack(pack),
                Err(error) => problems.push(error),
            }
        }
        problems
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

    /// Tells the session behind `endpoint` about future changes.
    pub fn listen(&self, endpoint: Endpoint) {
        lock(&self.listeners).push(endpoint);
    }

    fn changed(&self) {
        let message = Message::notification(CHANGED, Value::Null);
        lock(&self.listeners).retain(|endpoint| endpoint.send(&message).is_ok());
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

fn to_value<T: Serialize>(value: &T) -> Result<Value> {
    serde_json::to_value(value)
        .map_err(|e| Error::new("protocol.result.invalid").with("reason", e.to_string()))
}

fn from_value<T: for<'de> Deserialize<'de>>(params: Value) -> Result<T> {
    serde_json::from_value(params)
        .map_err(|e| Error::new("protocol.params.invalid").with("reason", e.to_string()))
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
pub fn system_locales() -> Vec<String> {
    sys_locale::get_locales().collect()
}

#[cfg(test)]
#[path = "i18n_test.rs"]
mod tests;
