//! Rule `plugin-independence`: a plugin lives in its own folder under `plugins/`, and the core
//! (`crates/`, `frontend/`) only offers capabilities, never a particular plugin's code.
//!
//! The core's shipped files (tests and fixtures are exempt: they may load real plugins to check
//! the capabilities against them) must not:
//! - name the id of a plugin under `plugins/` (any `plugins/**/plugin.toml`);
//! - reach into the repository's `plugins/` by a relative path (an import, `include_str!`,
//!   `#[path]`…);
//! - depend on a plugin's npm package (`plugins/**/package.json`), by name or by path.
//!
//! A cargo dependency of a core crate on a crate under `plugins/` is reported by the
//! dependency graph check in `layer_deps.rs` under the same rule.

use std::path::Path;

use super::{SourceFile, Violation, is_allowed};

pub const RULE: &str = "plugin-independence";

/// Where the core lives.
const CORE: &[&str] = &["crates/", "frontend/"];

/// Whether `path` is part of the core's shipped code (not a test or fixture).
pub fn is_core_code(path: &Path) -> bool {
    let text = path.to_string_lossy().replace('\\', "/");
    if !CORE.iter().any(|prefix| text.starts_with(prefix)) {
        return false;
    }
    let name = text.rsplit('/').next().unwrap_or_default();
    let test = name.ends_with("_test.rs")
        || name.contains(".test.")
        || name.contains(".spec.")
        || text.contains("/fixtures/")
        || text.contains("/tests/")
        || text.contains("/node_modules/");
    !test
}

/// The ids of the plugins under `plugins/`, read from their manifests.
pub fn plugin_ids(files: &[SourceFile]) -> Vec<String> {
    let mut ids: Vec<String> = files
        .iter()
        .filter(|file| in_plugins(&file.path) && file.path.ends_with("plugin.toml"))
        .filter_map(|file| {
            let value: toml::Value = toml::from_str(&file.text).ok()?;
            Some(value.get("plugin")?.get("id")?.as_str()?.to_string())
        })
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

/// The names of the npm packages under `plugins/`.
pub fn plugin_packages(files: &[SourceFile]) -> Vec<String> {
    let mut names: Vec<String> = files
        .iter()
        .filter(|file| in_plugins(&file.path) && file.path.ends_with("package.json"))
        .filter_map(|file| {
            let value: serde_json::Value = serde_json::from_str(&file.text).ok()?;
            Some(value.get("name")?.as_str()?.to_string())
        })
        .collect();
    names.sort();
    names.dedup();
    names
}

fn in_plugins(path: &Path) -> bool {
    path.to_string_lossy()
        .replace('\\', "/")
        .starts_with("plugins/")
}

/// Whether `id` appears in `line` as a whole id (not as the start of a longer one).
fn names_id(line: &str, id: &str) -> bool {
    line.match_indices(id).any(|(start, _)| {
        let after = line[start + id.len()..].chars().next();
        let before = line[..start].chars().next_back();
        let part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
        !after.is_some_and(part) && !before.is_some_and(part)
    })
}

/// The quoted strings of `line`.
fn quoted(line: &str) -> Vec<&str> {
    let mut found = Vec::new();
    for quote in ['"', '\'', '`'] {
        let mut parts = line.split(quote);
        parts.next();
        while let Some(inside) = parts.next() {
            found.push(inside);
            // Skip the text between this string and the next.
            parts.next();
        }
    }
    found
}

/// `relative` resolved against `base` (a folder), both relative to the repository; `None` when
/// it is not a relative path or climbs out of the repository.
fn resolve(base: &[&str], relative: &str) -> Option<String> {
    let relative = relative.replace('\\', "/");
    if !relative.starts_with("../") && !relative.starts_with("./") {
        return None;
    }
    let mut parts = base.to_vec();
    for part in relative.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    Some(parts.join("/"))
}

/// The folders a relative path in `file` may be meant from: the file's own folder, and for a
/// crate's file the crate's folder (paths joined to `CARGO_MANIFEST_DIR`).
fn bases(file: &Path) -> Vec<Vec<&str>> {
    let Some(text) = file.to_str() else {
        return Vec::new();
    };
    let mut folder: Vec<&str> = text.split(['/', '\\']).collect();
    folder.pop();
    let mut bases = vec![folder.clone()];
    if folder.first() == Some(&"crates") && folder.len() > 3 {
        bases.push(folder[..3].to_vec());
    }
    bases
}

/// Whether `line` of `file` reaches into the repository's `plugins/` folder by a relative path.
fn reaches_plugins(file: &Path, line: &str) -> bool {
    let bases = bases(file);
    quoted(line)
        .into_iter()
        .flat_map(|text| bases.iter().filter_map(move |base| resolve(base, text)))
        .any(|target| target == "plugins" || target.starts_with("plugins/"))
}

pub fn check(files: &[SourceFile]) -> Vec<Violation> {
    check_with(files, &plugin_ids(files), &plugin_packages(files))
}

pub fn check_with(files: &[SourceFile], ids: &[String], packages: &[String]) -> Vec<Violation> {
    let mut violations = Vec::new();
    for file in files.iter().filter(|file| is_core_code(&file.path)) {
        let manifest = file.path.ends_with("package.json");
        for (index, line) in file.text.lines().enumerate() {
            if is_allowed(line, RULE) {
                continue;
            }
            let mut found = |message: String| {
                violations.push(Violation {
                    rule: RULE,
                    path: file.path.clone(),
                    line: index + 1,
                    message,
                });
            };
            if let Some(id) = ids.iter().find(|id| names_id(line, id)) {
                found(format!(
                    "the core names plugin `{id}`; offer a capability any plugin can use instead"
                ));
            }
            if reaches_plugins(&file.path, line) {
                found(
                    "the core reaches into plugins/; a plugin's files belong to its package only"
                        .into(),
                );
            }
            if manifest
                && let Some(package) = packages
                    .iter()
                    .find(|name| line.contains(&format!("\"{name}\"")))
            {
                found(format!(
                    "the core depends on plugin package `{package}`; plugins bring their own dependencies"
                ));
            }
        }
    }
    violations
}

#[cfg(test)]
#[path = "plugin_independence_test.rs"]
mod tests;
