//! A project's Cargo packages: what a file belongs to and where a test is written.

use std::path::{Path, PathBuf};

use toml::Table;

use crate::source;

/// What of a package Cargo builds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Lib,
    Bin(String),
    Example(String),
    Test(String),
    Bench(String),
}

impl Target {
    /// Cargo's flags that choose it.
    pub fn flags(&self) -> String {
        match self {
            Self::Lib => "--lib".into(),
            Self::Bin(name) => format!("--bin {name}"),
            Self::Example(name) => format!("--example {name}"),
            Self::Test(name) => format!("--test {name}"),
            Self::Bench(name) => format!("--bench {name}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub name: String,
    pub folder: PathBuf,
    /// Where its workspace is, or itself.
    pub workspace: PathBuf,
}

/// A file as part of what is built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub package: Package,
    pub target: Target,
    /// The file its target starts with.
    pub root: PathBuf,
    /// The modules from there to the file.
    pub modules: Vec<String>,
}

fn manifest(folder: &Path) -> Option<Table> {
    let text = std::fs::read_to_string(folder.join("Cargo.toml")).ok()?;
    text.parse().ok()
}

/// The name of the package in `folder`.
pub fn name(folder: &Path) -> Option<String> {
    let manifest = manifest(folder)?;
    let name = manifest.get("package")?.get("name")?.as_str()?;
    Some(name.to_string())
}

/// The package within `project` that has the file at `path`.
fn package(project: &Path, path: &Path) -> Option<Package> {
    let above = || {
        path.ancestors()
            .skip(1)
            .take_while(|dir| dir.starts_with(project))
    };
    let (folder, name) = above().find_map(|dir| Some((dir, name(dir)?)))?;
    let workspace = above()
        .find(|dir| manifest(dir).is_some_and(|manifest| manifest.contains_key("workspace")))
        .unwrap_or(folder);
    Some(Package {
        name,
        folder: folder.to_path_buf(),
        workspace: workspace.to_path_buf(),
    })
}

fn stem(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default();
    stem.to_string_lossy().into_owned()
}

/// Makes the target of a kind from its name.
type Made = fn(String) -> Target;

/// The target that starts with the file at `path`: declared in the manifest, or by Cargo's own
/// places for them.
fn target(package: &Package, path: &Path) -> Option<Target> {
    let kinds: [(&str, &str, Made); 4] = [
        ("bin", "src/bin", Target::Bin),
        ("example", "examples", Target::Example),
        ("test", "tests", Target::Test),
        ("bench", "benches", Target::Bench),
    ];
    let manifest = manifest(&package.folder)?;
    let is = |table: &toml::Value| {
        let own = table.get("path").and_then(toml::Value::as_str);
        own.is_some_and(|own| package.folder.join(own) == path)
    };
    if manifest.get("lib").is_some_and(is) {
        return Some(Target::Lib);
    }
    for (key, folder, make) in kinds {
        let declared = manifest.get(key).and_then(toml::Value::as_array);
        if let Some(table) = declared.into_iter().flatten().find(|table| is(table)) {
            let name = table.get("name")?.as_str()?;
            return Some(make(name.to_string()));
        }
        let Ok(inner) = path.strip_prefix(package.folder.join(folder)) else {
            continue;
        };
        return match inner.components().count() {
            1 => Some(make(stem(path))),
            2 if stem(path) == "main" => Some(make(stem(path.parent()?))),
            _ => None,
        };
    }
    match path
        .strip_prefix(package.folder.join("src"))
        .ok()?
        .to_str()?
    {
        "lib.rs" => Some(Target::Lib),
        "main.rs" => Some(Target::Bin(package.name.clone())),
        _ => None,
    }
}

/// The modules from the folder `base` to the file at `path`.
fn modules(base: &Path, path: &Path) -> Option<Vec<String>> {
    let inner = path.strip_prefix(base).ok()?.with_extension("");
    let mut names: Vec<String> = inner
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    if names.last().is_some_and(|name| name == "mod") {
        names.pop();
    }
    Some(names)
}

/// What the file at `path` is part of.
pub fn place(project: &Path, path: &Path) -> Option<Place> {
    if path.extension()? != "rs" {
        return None;
    }
    let package = package(project, path)?;
    if let Some(target) = target(&package, path) {
        return Some(Place {
            package,
            target,
            root: path.to_path_buf(),
            modules: Vec::new(),
        });
    }
    // The nearest folder above whose target has the module.
    let near = path
        .ancestors()
        .skip(1)
        .take_while(|dir| dir.starts_with(&package.folder));
    for base in near {
        let Some(modules) = modules(base, path).filter(|modules| !modules.is_empty()) else {
            continue;
        };
        let mut roots: Vec<PathBuf> = ["lib.rs", "main.rs"].map(|name| base.join(name)).into();
        if !base.ends_with("src") {
            let files = std::fs::read_dir(base).into_iter().flatten().flatten();
            roots.extend(files.map(|file| file.path()));
        }
        let found = roots.into_iter().find_map(|root| {
            let target = target(&package, &root)?;
            let text = std::fs::read_to_string(&root).ok()?;
            let has = source::read(&text).modules.contains(&modules[0]);
            has.then_some((root, target))
        });
        if let Some((root, target)) = found {
            return Some(Place {
                package,
                target,
                root,
                modules,
            });
        }
    }
    None
}

/// The file and line, counted from 0, of the test `name` of the target that starts with `root`.
pub fn test(root: &Path, name: &str) -> Option<(PathBuf, usize)> {
    let base = root.parent()?;
    let parts: Vec<&str> = name.split("::").collect();
    for count in (0..parts.len()).rev() {
        let (outer, inner) = parts.split_at(count);
        let files = if count == 0 {
            vec![root.to_path_buf()]
        } else {
            let path: PathBuf = outer.iter().collect();
            let path = base.join(path);
            vec![path.with_extension("rs"), path.join("mod.rs")]
        };
        let inner = inner.join("::");
        for file in files {
            let Ok(text) = std::fs::read_to_string(&file) else {
                continue;
            };
            let tests = source::read(&text).tests;
            if let Some((line, _)) = tests.into_iter().find(|(_, name)| *name == inner) {
                return Some((file, line));
            }
        }
    }
    None
}

#[cfg(test)]
#[path = "package_test.rs"]
mod tests;
