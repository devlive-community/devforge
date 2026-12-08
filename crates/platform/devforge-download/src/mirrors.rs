//! Mirror rewrite rules: a URL prefix is replaced by a mirror's.

use std::sync::OnceLock;

use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MirrorRule {
    pub from: String,
    pub to: String,
}

impl MirrorRule {
    fn rewrite(&self, url: &str) -> Option<String> {
        url.strip_prefix(&self.from)
            .map(|rest| format!("{}{rest}", self.to))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MirrorPreset {
    pub id: String,
    pub rules: Vec<MirrorRule>,
}

#[derive(Debug, Deserialize)]
struct PresetFile {
    preset: Vec<MirrorPreset>,
}

/// The mirror presets shipped with the platform (`mirrors.toml`).
pub fn presets() -> &'static [MirrorPreset] {
    static PRESETS: OnceLock<Vec<MirrorPreset>> = OnceLock::new();
    PRESETS.get_or_init(|| {
        toml::from_str::<PresetFile>(include_str!("mirrors.toml"))
            .map(|file| file.preset)
            .unwrap_or_else(|error| {
                tracing::error!(%error, "the mirror presets are invalid");
                Vec::new()
            })
    })
}

/// Where a download may come from, in the order to try.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub url: String,
    /// Whether a rule rewrote it.
    pub mirror: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mirrors {
    /// The user's or the organisation's own rules (an internal repository); they apply to
    /// every download and come first.
    pub custom: Vec<MirrorRule>,
    /// A preset's rules; they apply only to downloads with a checksum.
    pub preset: Vec<MirrorRule>,
    /// Never fall back to the original address (no public downloads).
    pub only: bool,
}

impl Mirrors {
    /// The mirror set with the preset `id` (unknown ids add nothing).
    pub fn with_preset(mut self, id: &str) -> Self {
        self.preset = presets()
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.rules.clone())
            .unwrap_or_default();
        self
    }

    /// The sources for `url`. The longest matching prefix of each kind wins.
    pub fn sources(&self, url: &str, verified: bool) -> Result<Vec<Source>> {
        let mut sources: Vec<Source> = Vec::new();
        let mut add = |rules: &[MirrorRule]| {
            if let Some(rewritten) = rules
                .iter()
                .filter(|r| url.starts_with(&r.from))
                .max_by_key(|r| r.from.len())
                .and_then(|r| r.rewrite(url))
                && !sources.iter().any(|s| s.url == rewritten)
            {
                sources.push(Source {
                    url: rewritten,
                    mirror: true,
                });
            }
        };
        add(&self.custom);
        if verified {
            add(&self.preset);
        }
        if self.only {
            if sources.is_empty() {
                return Err(Error::new("download.no-mirror").with("url", url));
            }
        } else if !sources.iter().any(|s| s.url == url) {
            sources.push(Source {
                url: url.to_string(),
                mirror: false,
            });
        }
        Ok(sources)
    }
}

#[cfg(test)]
#[path = "mirrors_test.rs"]
mod tests;
