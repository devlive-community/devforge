//! Rule `plugin-texts`: every text a plugin's manifest names by key (its own name, a tool
//! window's title, an action's text…) is in the plugin's `locales/en.json`.
//!
//! A key without its English text reaches the user as the bare key, wherever the core cannot
//! find it: a disabled plugin, a package waiting for its install, the plugins page. The core
//! looks a key up in the plugin's own locales, so the English file is the one place it must be.
//!
//! Messages use ICU MessageFormat (`{name}`): a message of a plugin's `locales/*.json` written
//! with `{{name}}` would show its braces to the user, so it is reported too.
//!
//! Text fields are those named in [`TEXT_FIELDS`]; `extension-points` and `dependencies` hold
//! ids, not texts, and are skipped. Language packs name only their own name here.

use std::path::{Path, PathBuf};

use super::{SourceFile, Violation};

pub const RULE: &str = "plugin-texts";

/// Manifest fields whose value is a translation key.
const TEXT_FIELDS: &[&str] = &[
    "name",
    "title",
    "text",
    "label",
    "description",
    "tooltip",
    "placeholder",
    // The names of a setting's values, one key per value.
    "x-enumTitles",
];

/// Top-level tables that hold ids, not texts.
const NOT_TEXTS: &[&str] = &["extension-points", "dependencies", "pack"];

/// A table of patterns and commands inside a contribution (how a language's tests are run).
const PATTERNS: &str = "rules";

pub fn check(files: &[SourceFile]) -> Vec<Violation> {
    let mut violations = Vec::new();
    for manifest in files.iter().filter(|file| is_manifest(&file.path)) {
        let Ok(value) = toml::from_str::<toml::Value>(&manifest.text) else {
            continue;
        };
        let folder = manifest.path.parent().unwrap_or(Path::new(""));
        let english = folder.join("locales").join("en.json");
        let known: serde_json::Map<String, serde_json::Value> = files
            .iter()
            .find(|file| file.path == english)
            .and_then(|file| serde_json::from_str(&file.text).ok())
            .unwrap_or_default();
        let mut keys = Vec::new();
        if let Some(table) = value.as_table() {
            for (name, entry) in table {
                if !NOT_TEXTS.contains(&name.as_str()) {
                    collect(entry, name, &mut keys);
                }
            }
        }
        for key in keys {
            if known.contains_key(&key) {
                continue;
            }
            violations.push(Violation {
                rule: RULE,
                path: manifest.path.clone(),
                line: line_of(&manifest.text, &key),
                message: format!("`{key}` has no text in {}", display(&english)),
            });
        }
    }
    for locale in files.iter().filter(|file| is_locale(&file.path)) {
        for (index, line) in locale.text.lines().enumerate() {
            if line.contains("{{") {
                violations.push(Violation {
                    rule: RULE,
                    path: locale.path.clone(),
                    line: index + 1,
                    message: "messages use ICU placeholders `{name}`, not `{{name}}`".into(),
                });
            }
        }
    }
    violations
}

fn is_locale(path: &Path) -> bool {
    path.starts_with("plugins")
        && path.extension().is_some_and(|e| e == "json")
        && path
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|name| name == "locales")
}

fn is_manifest(path: &Path) -> bool {
    path.starts_with("plugins") && path.ends_with("plugin.toml")
}

fn collect(value: &toml::Value, field: &str, keys: &mut Vec<String>) {
    match value {
        toml::Value::String(text) if TEXT_FIELDS.contains(&field) => {
            if !keys.contains(text) {
                keys.push(text.clone());
            }
        }
        toml::Value::Table(table) => {
            for (name, entry) in table {
                if name != PATTERNS {
                    collect(entry, name, keys);
                }
            }
        }
        // An array keeps the field it belongs to: `[[actions]]` entries are tables anyway.
        toml::Value::Array(items) => {
            for item in items {
                collect(item, field, keys);
            }
        }
        _ => {}
    }
}

/// The first line quoting `key`, 1-based; 1 if none does.
fn line_of(text: &str, key: &str) -> usize {
    let quoted = format!("\"{key}\"");
    text.lines()
        .position(|line| line.contains(&quoted))
        .map_or(1, |index| index + 1)
}

fn display(path: &Path) -> String {
    PathBuf::from(path).to_string_lossy().replace('\\', "/")
}

#[cfg(test)]
#[path = "plugin_texts_test.rs"]
mod tests;
