//! A project's Cargo packages: what a file belongs to and where a test is written.

use std::path::{Component, Path, PathBuf};

use toml::Table;

use crate::source::{self, Module, Source};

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

/// How many files that hold one another are followed.
const DEEPEST: usize = 32;

fn read(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

/// `path` without `.` and `..`.
fn plain(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                plain.pop();
            }
            part => plain.push(part),
        }
    }
    plain
}

/// The files that may hold `module` of the file at `path`, the likeliest first.
fn files(path: &Path, module: &Module) -> Vec<PathBuf> {
    let Some(folder) = path.parent() else {
        return Vec::new();
    };
    let Some((name, around)) = module.names.split_last() else {
        return Vec::new();
    };
    // The modules of `order.rs` are in `order`, unless something brings it in by its path or it
    // starts a target: then they are beside it.
    let bases = [folder.join(stem(path)), folder.to_path_buf()];
    if let Some(own) = &module.path {
        if around.is_empty() {
            return vec![plain(&folder.join(own))];
        }
        return bases
            .iter()
            .map(|base| {
                let base = around
                    .iter()
                    .fold(base.clone(), |base, name| base.join(name));
                plain(&base.join(own))
            })
            .collect();
    }
    bases
        .iter()
        .flat_map(|base| {
            let base = around
                .iter()
                .fold(base.clone(), |base, name| base.join(name));
            [
                base.join(format!("{name}.rs")),
                base.join(name).join("mod.rs"),
            ]
        })
        .collect()
}

/// The files that may bring in the one at `path` by Rust's own places.
fn above(package: &Package, path: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let folders = path
        .ancestors()
        .skip(1)
        .take_while(|dir| dir.starts_with(&package.folder));
    for base in folders {
        found.extend(["lib.rs", "main.rs", "mod.rs"].map(|name| base.join(name)));
        found.push(base.with_extension("rs"));
        if !base.ends_with("src") {
            let beside = std::fs::read_dir(base).into_iter().flatten().flatten();
            let beside = beside.map(|file| file.path());
            found.extend(beside.filter(|file| target(package, file).is_some()));
        }
    }
    found
}

/// The files beside the one at `path` that name it, as `#[path = "…"]` does.
fn beside(_: &Package, path: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let named = [format!("\"{name}\""), format!("/{name}\"")];
    let beside = path.parent().and_then(|dir| std::fs::read_dir(dir).ok());
    for file in beside.into_iter().flatten().flatten().map(|f| f.path()) {
        if file.extension().is_some_and(|e| e == "rs")
            && read(&file).is_some_and(|text| named.iter().any(|name| text.contains(name)))
        {
            found.push(file);
        }
    }
    found
}

/// The file that the target with the one at `path` starts with, that target, and the modules
/// from there.
fn from_root(
    package: &Package,
    path: &Path,
    below: &mut Vec<PathBuf>,
) -> Option<(PathBuf, Target, Vec<String>)> {
    if let Some(target) = target(package, path) {
        return Some((path.to_path_buf(), target, Vec::new()));
    }
    if below.len() >= DEEPEST {
        return None;
    }
    below.push(path.to_path_buf());
    let mut asked: Vec<PathBuf> = Vec::new();
    // All files of the folder are read only when none above has it.
    let holders = [above, beside];
    for holder in holders.into_iter().flat_map(|find| find(package, path)) {
        if below.contains(&holder) || asked.contains(&holder) {
            continue;
        }
        asked.push(holder.clone());
        let Some(text) = read(&holder) else {
            continue;
        };
        let modules = source::read(&text).modules;
        let Some(module) = modules
            .into_iter()
            .find(|module| files(&holder, module).iter().any(|file| file == path))
        else {
            continue;
        };
        if let Some((root, target, mut names)) = from_root(package, &holder, below) {
            names.extend(module.names);
            return Some((root, target, names));
        }
    }
    None
}

/// What the file at `path` is part of.
pub fn place(project: &Path, path: &Path) -> Option<Place> {
    if path.extension()? != "rs" {
        return None;
    }
    let package = package(project, path)?;
    let (root, target, modules) = from_root(&package, path, &mut Vec::new())?;
    Some(Place {
        package,
        target,
        root,
        modules,
    })
}

/// The modules of the file at `path` that other files hold and that have tests, with the lines
/// they are declared at: `#[path = "shop_test.rs"] mod tests;`.
pub fn suites(path: &Path, source: &Source) -> Vec<(usize, String)> {
    let has = |module: &&Module| {
        let file = files(path, module).into_iter().find_map(|file| read(&file));
        file.is_some_and(|text| !source::read(&text).tests.is_empty())
    };
    let modules = source.modules.iter().filter(has);
    modules
        .map(|module| (module.line, module.names.join("::")))
        .collect()
}

/// Whether `test`, which may stand for several, is the one with the parts `name`.
fn is_test(test: &str, name: &str) -> bool {
    test == name || test.ends_with("::") && name.starts_with(test)
}

/// The file and line, counted from 0, of the test `name` of the target that starts with `root`.
pub fn test(root: &Path, name: &str) -> Option<(PathBuf, usize)> {
    let mut left = vec![(root.to_path_buf(), name.to_string())];
    let mut looked = 0;
    while let Some((file, name)) = left.pop() {
        looked += 1;
        if looked > DEEPEST {
            break;
        }
        let Some(text) = read(&file) else {
            continue;
        };
        let source = source::read(&text);
        if let Some((line, _)) = source.tests.iter().find(|(_, test)| is_test(test, &name)) {
            return Some((file, *line));
        }
        for module in &source.modules {
            let start = format!("{}::", module.names.join("::"));
            if let Some(rest) = name.strip_prefix(&start) {
                let held = files(&file, module).into_iter().find(|file| file.is_file());
                left.extend(held.map(|file| (file, rest.to_string())));
            }
        }
    }
    None
}

#[cfg(test)]
#[path = "package_test.rs"]
mod tests;
