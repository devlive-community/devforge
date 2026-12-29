//! What the project's dependencies are licensed under, as their own files on this computer say:
//! the POMs beside the jars of Maven and Gradle, `node_modules`, and Cargo's registry.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use devforge_base::Result;
use serde::Serialize;
use serde_json::Value;

use crate::files;

/// Parents of a POM looked at; more is a circle.
const MOST_PARENTS: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Jvm,
    Npm,
    Cargo,
}

/// A dependency, and the licences it names; none when it does not say.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Item {
    pub kind: Kind,
    pub name: String,
    pub version: String,
    pub licences: Vec<String>,
    /// The file that says so, or that says nothing; none when it is not on this computer.
    pub file: Option<PathBuf>,
}

/// The usual short name of the licence called `name`, at `url`; the name when it is not known.
fn short(name: &str, url: &str) -> String {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let all = format!("{name} {url}").to_lowercase();
    let has = |part: &str| all.contains(part);
    let known = if has("lgpl")
        || has("lesser general")
        || has("affero")
        || has("agpl")
        || has("classpath")
    {
        // Their versions and exceptions matter: as they are written.
        None
    } else if has("apache")
        && (has("2.0")
            || has("version 2")
            || has("apache 2")
            || has("apache-2")
            || has("license-2"))
    {
        Some("Apache-2.0")
    } else if has("bsd")
        && (has("3-clause") || has("3 clause") || has("bsd-3") || has("new bsd") || has("revised"))
    {
        Some("BSD-3-Clause")
    } else if has("bsd")
        && (has("2-clause") || has("2 clause") || has("bsd-2") || has("simplified"))
    {
        Some("BSD-2-Clause")
    } else if has("eclipse public") && (has("2.0") || has("v2") || has("v 2") || has("epl-2")) {
        Some("EPL-2.0")
    } else if has("eclipse public") && (has("1.0") || has("v1") || has("v 1")) {
        Some("EPL-1.0")
    } else if has("eclipse distribution") {
        Some("EDL-1.0")
    } else if [
        "mit",
        "mit license",
        "the mit license",
        "the mit license (mit)",
        "mit-license",
    ]
    .contains(&name.to_lowercase().as_str())
    {
        Some("MIT")
    } else {
        None
    };
    match known {
        Some(known) => known.to_string(),
        None if name.is_empty() => url.to_string(),
        None => name,
    }
}

/// The licence expression `text` with its choices in one order, so that `MIT/Apache-2.0`, as it
/// was once written, and `Apache-2.0 OR MIT` are the same.
fn choice(text: &str) -> String {
    let whole = text
        .strip_prefix('(')
        .and_then(|text| text.strip_suffix(')'));
    let text = whole
        .filter(|text| !text.contains(['(', ')']))
        .unwrap_or(text);
    let text = text.replace('/', " OR ");
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.contains(['(', ')']) || text.contains(" AND ") {
        return text;
    }
    let mut choices: Vec<&str> = text.split(" OR ").collect();
    choices.sort_unstable();
    choices.join(" OR ")
}

/// `text` without its XML comments.
fn without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("<!--") {
        out.push_str(before);
        rest = after.split_once("-->").map_or("", |(_, rest)| rest);
    }
    out.push_str(rest);
    out
}

/// What is in the first element `name` of `text`, and what follows it.
fn element<'a>(text: &'a str, name: &str) -> Option<(&'a str, &'a str)> {
    let (_, inside) = text.split_once(&format!("<{name}>"))?;
    inside.split_once(&format!("</{name}>"))
}

fn value(text: &str, name: &str) -> String {
    let found = element(text, name).map_or("", |(inside, _)| inside.trim());
    [
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&apos;", "'"),
        ("&amp;", "&"),
    ]
    .iter()
    .fold(found.to_string(), |text, (coded, plain)| {
        text.replace(coded, plain)
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Coordinates {
    group: String,
    artifact: String,
    version: String,
}

/// The licences and the parent the POM `text` names.
fn read_pom(text: &str) -> (Vec<String>, Option<Coordinates>) {
    let text = without_comments(text);
    let mut licences = Vec::new();
    let mut rest = element(&text, "licenses").map_or("", |(inside, _)| inside);
    while let Some((one, after)) = element(rest, "license") {
        let licence = short(&value(one, "name"), &value(one, "url"));
        if !licence.is_empty() && !licences.contains(&licence) {
            licences.push(licence);
        }
        rest = after;
    }
    let parent = element(&text, "parent").map(|(parent, _)| Coordinates {
        group: value(parent, "groupId"),
        artifact: value(parent, "artifactId"),
        version: value(parent, "version"),
    });
    (licences, parent)
}

/// Where jars and their POMs are kept.
#[derive(Debug, Clone)]
enum Repository {
    /// `org/slf4j/slf4j-api/2.0.16/slf4j-api-2.0.16.pom` under this folder.
    Maven(PathBuf),
    /// `org.slf4j/slf4j-api/2.0.16/<hash>/slf4j-api-2.0.16.pom` under this folder.
    Gradle(PathBuf),
}

impl Repository {
    /// The one the jar at `jar` of `of` is in.
    fn holding(jar: &Path, of: &Coordinates) -> Option<Self> {
        let mut maven = jar.parent()?;
        let ends = of
            .group
            .split('.')
            .chain([of.artifact.as_str(), of.version.as_str()]);
        let ends: Vec<&str> = ends.collect();
        if ends.iter().rev().all(|end| {
            let fits = maven.file_name().is_some_and(|name| name == *end);
            maven = maven.parent().unwrap_or(maven);
            fits
        }) {
            return Some(Self::Maven(maven.to_path_buf()));
        }
        let version = jar.parent()?.parent()?;
        let artifact = version.parent()?;
        let group = artifact.parent()?;
        let fits = group.file_name()? == of.group.as_str()
            && artifact.file_name()? == of.artifact.as_str();
        fits.then(|| group.parent().map(|root| Self::Gradle(root.to_path_buf())))?
    }

    fn pom(&self, of: &Coordinates) -> Option<PathBuf> {
        let name = format!("{}-{}.pom", of.artifact, of.version);
        match self {
            Self::Maven(root) => {
                let folder = of
                    .group
                    .split('.')
                    .fold(root.clone(), |at, part| at.join(part));
                Some(folder.join(&of.artifact).join(&of.version).join(name))
                    .filter(|pom| pom.is_file())
            }
            Self::Gradle(root) => {
                let folder = root.join(&of.group).join(&of.artifact).join(&of.version);
                let hashes = std::fs::read_dir(folder).ok()?.flatten();
                hashes
                    .map(|hash| hash.path().join(&name))
                    .find(|pom| pom.is_file())
            }
        }
    }
}

/// The path a `file://` address of the project model names.
fn local(url: &str) -> Option<PathBuf> {
    let path = url.strip_prefix("file://")?;
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let coded = (bytes[at] == b'%')
            .then(|| {
                path.get(at + 1..at + 3)
                    .and_then(|hex| u8::from_str_radix(hex, 16).ok())
            })
            .flatten();
        out.push(coded.unwrap_or(bytes[at]));
        at += if coded.is_some() { 3 } else { 1 };
    }
    let path = String::from_utf8(out).ok()?;
    // `/C:/Users` on Windows.
    let drive = path.as_bytes().get(2) == Some(&b':');
    Some(PathBuf::from(if drive { &path[1..] } else { &path }))
}

/// The licence of the library at `jar`, its own or the nearest parent's, and the POM saying so.
fn of_jar(jar: &Path, of: &Coordinates) -> (Vec<String>, Option<PathBuf>) {
    let Some(repository) = Repository::holding(jar, of) else {
        return (Vec::new(), None);
    };
    let own = repository.pom(of);
    let mut next = own.clone();
    for _ in 0..MOST_PARENTS {
        let Some(pom) = next else { break };
        let (licences, parent) = files::text(&pom)
            .map(|text| read_pom(&text))
            .unwrap_or_default();
        if !licences.is_empty() {
            return (licences, Some(pom));
        }
        next = parent.and_then(|parent| repository.pom(&parent));
    }
    (Vec::new(), own)
}

/// The libraries of the project model `model`, as `workspace/get` answers it.
pub fn jvm(model: &Value) -> Vec<Item> {
    let mut items = Vec::new();
    for library in model["project"]["libraries"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let mut parts = library["coordinates"]
            .as_str()
            .unwrap_or_default()
            .split(':');
        let (Some(group), Some(artifact)) = (parts.next(), parts.next()) else {
            continue;
        };
        let version = parts.next().unwrap_or_default();
        let of = Coordinates {
            group: group.into(),
            artifact: artifact.into(),
            version: version.into(),
        };
        let jar = library["classes"][0].as_str().and_then(local);
        let (licences, file) = jar.map(|jar| of_jar(&jar, &of)).unwrap_or_default();
        items.push(Item {
            kind: Kind::Jvm,
            name: format!("{group}:{artifact}"),
            version: version.into(),
            licences,
            file,
        });
    }
    items
}

/// The licences a `package.json` names, in any of the ways it was ever done.
fn of_package(package: &Value) -> Vec<String> {
    let name = |one: &Value| {
        one.as_str()
            .or_else(|| one["type"].as_str())
            .map(|name| match name {
                // A file or an address, not an expression.
                _ if name.contains(':') || name.starts_with("SEE ") => name.to_string(),
                _ => choice(name),
            })
    };
    let many = package["licenses"].as_array().into_iter().flatten();
    [&package["license"]]
        .into_iter()
        .chain(many)
        .filter_map(name)
        .filter(|name| !name.is_empty())
        .collect()
}

/// The folders of packages in the `node_modules` at `folder`: scoped ones are one deeper.
fn packages_in(folder: &Path) -> Vec<PathBuf> {
    let children = |folder: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .collect()
    };
    let begins = |path: &Path, with: char| {
        path.file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with(with))
    };
    let mut found = Vec::new();
    for path in children(folder) {
        if begins(&path, '@') {
            found.extend(children(&path));
        } else if !begins(&path, '.') {
            found.push(path);
        }
    }
    found
}

/// The packages installed for the `package.json` files `owners`.
fn npm(owners: &[PathBuf], check: &dyn Fn() -> Result<()>) -> Result<Vec<Item>> {
    let mut items = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let mut pending: Vec<PathBuf> = owners
        .iter()
        .filter_map(|file| Some(file.parent()?.join("node_modules")))
        .collect();
    while let Some(folder) = pending.pop() {
        check()?;
        // pnpm keeps each package in a folder of its own, and links to it.
        for kept in std::fs::read_dir(folder.join(".pnpm"))
            .into_iter()
            .flatten()
            .flatten()
        {
            pending.push(kept.path().join("node_modules"));
        }
        for package in packages_in(&folder) {
            let Ok(real) = package.canonicalize() else {
                continue;
            };
            if !seen.insert(real) {
                continue;
            }
            // Those of the project itself are linked from outside `node_modules`.
            let linked_own = std::fs::read_link(&package).is_ok()
                && package
                    .canonicalize()
                    .is_ok_and(|real| !real.iter().any(|part| part == "node_modules"));
            if linked_own {
                continue;
            }
            pending.push(package.join("node_modules"));
            let file = package.join("package.json");
            let Some(json) =
                files::text(&file).and_then(|text| serde_json::from_str::<Value>(&text).ok())
            else {
                continue;
            };
            let (Some(name), Some(version)) = (json["name"].as_str(), json["version"].as_str())
            else {
                continue;
            };
            let item = Item {
                kind: Kind::Npm,
                name: name.into(),
                version: version.into(),
                licences: of_package(&json),
                file: Some(file),
            };
            items
                .entry((item.name.clone(), item.version.clone()))
                .or_insert(item);
        }
    }
    Ok(items.into_values().collect())
}

/// The crates the `Cargo.lock` files `locks` name, as the registries under `home` have them.
fn cargo(locks: &[PathBuf], home: Option<&Path>) -> Vec<Item> {
    let registries: Vec<PathBuf> = home
        .and_then(|home| std::fs::read_dir(home.join("registry/src")).ok())
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    let mut items = BTreeMap::new();
    for lock in locks {
        let Some(lock) =
            files::text(lock).and_then(|text| toml::from_str::<toml::Table>(&text).ok())
        else {
            continue;
        };
        for package in lock
            .get("package")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
        {
            let text = |key: &str| package.get(key).and_then(toml::Value::as_str);
            // Those of the project itself come from nowhere.
            let (Some(name), Some(version), Some(_)) =
                (text("name"), text("version"), text("source"))
            else {
                continue;
            };
            let folder = format!("{name}-{version}");
            let file = registries
                .iter()
                .map(|all| all.join(&folder).join("Cargo.toml"))
                .find(|file| file.is_file());
            let manifest = file
                .as_deref()
                .and_then(files::text)
                .and_then(|text| toml::from_str::<toml::Table>(&text).ok());
            let licence = manifest
                .as_ref()
                .and_then(|manifest| manifest.get("package")?.get("license")?.as_str());
            let item = Item {
                kind: Kind::Cargo,
                name: name.into(),
                version: version.into(),
                licences: licence.map(choice).into_iter().collect(),
                file,
            };
            items
                .entry((item.name.clone(), item.version.clone()))
                .or_insert(item);
        }
    }
    items.into_values().collect()
}

/// The dependencies of the project at `root`, whose model is `model`; `cargo_home` is where
/// Cargo keeps what it downloads.
pub fn all(
    root: &Path,
    model: &Value,
    cargo_home: Option<&Path>,
    check: &dyn Fn() -> Result<()>,
) -> Result<Vec<Item>> {
    let (found, _) = files::own(
        root,
        |name| name == "package.json" || name == "Cargo.lock",
        check,
    )?;
    let (packages, locks): (Vec<PathBuf>, Vec<PathBuf>) = found
        .into_iter()
        .partition(|file| file.ends_with("package.json"));
    let mut items = jvm(model);
    items.extend(npm(&packages, check)?);
    items.extend(cargo(&locks, cargo_home));
    items.sort();
    items.dedup_by(|a, b| (a.kind, &a.name, &a.version) == (b.kind, &b.name, &b.version));
    Ok(items)
}

/// `items` as a table other programs read.
pub fn csv(items: &[Item]) -> String {
    let cell = |text: &str| {
        // A spreadsheet would run what begins so.
        let text = if text.starts_with(['=', '+', '-', '@']) {
            format!("'{text}")
        } else {
            text.to_string()
        };
        if text.contains([',', '"', '\n']) {
            format!("\"{}\"", text.replace('"', "\"\""))
        } else {
            text
        }
    };
    let mut out = String::from("Kind,Name,Version,License\n");
    for item in items {
        let kind = match item.kind {
            Kind::Jvm => "Maven",
            Kind::Npm => "npm",
            Kind::Cargo => "Cargo",
        };
        let row = [kind, &item.name, &item.version, &item.licences.join("; ")].map(cell);
        out.push_str(&row.join(","));
        out.push('\n');
    }
    out
}

#[cfg(test)]
#[path = "licences_test.rs"]
mod tests;
