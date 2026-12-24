//! The versions a Gradle build writes down: in the coordinates of its scripts
//! (`"group:artifact:version"`, also with the version in a variable or `gradle.properties`) and
//! in its version catalogs (`gradle/*.versions.toml`). Read as text: what a script works out
//! while it runs is not seen.

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::{Path, PathBuf};

/// How deep build scripts are looked for, and how many are read.
const DEPTH: usize = 8;
const MOST: usize = 2000;

/// A version, what it is the version of, and where it is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declared {
    pub group: String,
    pub artifact: String,
    pub version: String,
    pub path: PathBuf,
    pub place: Range<usize>,
}

/// The files of the project at `root` that may name versions.
pub fn files(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: usize, found: &mut Vec<PathBuf>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if found.len() >= MOST {
                return;
            }
            if kind.is_dir() {
                let skipped = matches!(
                    name.as_str(),
                    "build" | "node_modules" | "target" | "out" | "src"
                );
                if !skipped && !name.starts_with('.') && depth < DEPTH {
                    walk(&entry.path(), depth + 1, found);
                }
            } else if name.ends_with(".gradle")
                || name.ends_with(".gradle.kts")
                || name.ends_with(".versions.toml")
                || name == "gradle.properties"
            {
                found.push(entry.path());
            }
        }
    }
    let mut found = Vec::new();
    walk(root, 0, &mut found);
    found
}

fn is_name(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

/// The strings of a script and where their text is, comments passed over.
fn strings(text: &str) -> Vec<(&str, Range<usize>)> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        if rest.starts_with("//") {
            at += rest.find('\n').unwrap_or(rest.len());
        } else if rest.starts_with("/*") {
            at += rest.find("*/").map_or(rest.len(), |end| end + 2);
        } else if c == '"' || c == '\'' {
            let start = at + 1;
            let end = text[start..]
                .find([c, '\n'])
                .map_or(text.len(), |end| start + end);
            found.push((&text[start..end], start..end));
            at = (end + 1).min(text.len());
        } else {
            at += c.len_utf8();
        }
    }
    found
}

/// Where `name` is given a value in a script (`name = "1.0"`).
fn variable(text: &str, name: &str) -> Option<(String, Range<usize>)> {
    strings(text).into_iter().find_map(|(value, place)| {
        let before = text[..place.start - 1]
            .trim_end()
            .strip_suffix('=')?
            .trim_end();
        let owner = before.strip_suffix(name)?;
        let whole = !owner.ends_with(|c: char| c.is_alphanumeric() || c == '_');
        whole.then(|| (value.to_string(), place))
    })
}

/// Where a `gradle.properties` gives `name` a value.
fn property(text: &str, name: &str) -> Option<(String, Range<usize>)> {
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        if let Some((key, value)) = line.split_once('=')
            && key.trim() == name
        {
            let start = at + key.len() + 1 + (value.len() - value.trim_start().len());
            let value = value.trim();
            return Some((value.to_string(), start..start + value.len()));
        }
        at += line.len();
    }
    None
}

/// The string `key` has in a line of a catalog: `key = "…"`.
fn field(line: &str, key: &str) -> Option<(String, Range<usize>)> {
    variable(line, key)
}

fn catalog(path: &Path, text: &str, found: &mut Vec<Declared>) {
    let mut section = "";
    let mut versions: BTreeMap<&str, (String, Range<usize>)> = BTreeMap::new();
    let mut libraries = Vec::new();
    let mut at = 0;
    for whole in text.split_inclusive('\n') {
        let line = whole.trim();
        if line.starts_with('[') {
            section = line;
        } else if !line.starts_with('#') {
            match (section, line.split_once('=')) {
                ("[versions]", Some((name, _))) => {
                    if let Some((value, place)) = field(whole, name.trim()) {
                        versions.insert(name.trim(), (value, at + place.start..at + place.end));
                    }
                }
                ("[libraries]", Some(_)) => libraries.push((at, whole)),
                _ => {}
            }
        }
        at += whole.len();
    }
    for (at, line) in libraries {
        let moved =
            |(value, place): (String, Range<usize>)| (value, at + place.start..at + place.end);
        let module = field(line, "module")
            .and_then(|(module, _)| {
                module
                    .split_once(':')
                    .map(|(g, a)| (g.to_string(), a.to_string()))
            })
            .or_else(|| Some((field(line, "group")?.0, field(line, "name")?.0)));
        let Some((group, artifact)) = module else {
            // `name = "group:artifact:version"`
            for (value, place) in strings(line) {
                coordinates(path, value, at + place.start, found);
            }
            continue;
        };
        let version = field(line, "version.ref")
            .and_then(|(name, _)| versions.get(name.as_str()).cloned())
            .or_else(|| field(line, "version").map(moved));
        if let Some((version, place)) = version {
            found.push(Declared {
                group,
                artifact,
                version,
                path: path.to_path_buf(),
                place,
            });
        }
    }
}

/// Takes `value`, written at `at`, for `group:artifact:version`, with a classifier or not.
fn coordinates(path: &Path, value: &str, at: usize, found: &mut Vec<Declared>) {
    let parts: Vec<&str> = value.split(':').collect();
    let [group, artifact, version, ..] = parts[..] else {
        return;
    };
    if parts.len() > 4 || !is_name(group) || !is_name(artifact) {
        return;
    }
    let version = version.split('@').next().unwrap_or(version);
    let start = at + group.len() + artifact.len() + 2;
    found.push(Declared {
        group: group.into(),
        artifact: artifact.into(),
        version: version.into(),
        path: path.to_path_buf(),
        place: start..start + version.len(),
    });
}

/// The versions `files`, each with its text, write down.
pub fn versions(files: &[(PathBuf, String)]) -> Vec<Declared> {
    let mut found = Vec::new();
    let is = |path: &Path, ending: &str| path.to_string_lossy().ends_with(ending);
    for (path, text) in files {
        if is(path, ".versions.toml") {
            catalog(path, text, &mut found);
        } else if !is(path, "gradle.properties") {
            for (value, place) in strings(text) {
                coordinates(path, value, place.start, &mut found);
            }
        }
    }
    found.retain_mut(|declared| {
        let Some(name) = declared.version.strip_prefix('$') else {
            return is_name(&declared.version)
                && declared.version.starts_with(|c: char| c.is_ascii_digit());
        };
        // `$name`, `${name}`: in the same script, else in the properties, the nearest first.
        let name = name
            .strip_prefix('{')
            .and_then(|n| n.strip_suffix('}'))
            .unwrap_or(name);
        let own = files.iter().find(|(path, _)| *path == declared.path);
        let above = declared.path.ancestors().skip(1).filter_map(|dir| {
            let file = dir.join("gradle.properties");
            files.iter().find(|(path, _)| *path == file)
        });
        let given = own
            .and_then(|(path, text)| Some((path, variable(text, name)?)))
            .or_else(|| {
                above
                    .into_iter()
                    .find_map(|(path, text)| Some((path, property(text, name)?)))
            });
        let Some((path, (version, place))) = given else {
            return false;
        };
        declared.path.clone_from(path);
        declared.place = place;
        declared.version = version;
        declared.version.starts_with(|c: char| c.is_ascii_digit())
    });
    found
}

#[cfg(test)]
#[path = "declared_test.rs"]
mod tests;
