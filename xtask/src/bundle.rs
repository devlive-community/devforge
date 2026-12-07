//! `cargo xtask bundle-plugins [--release]`: assembles the packages of the plugins the desktop
//! application ships with (crates/app/devforge-desktop/bundled-plugins.toml) into
//! `target/bundled-plugins/<plugin id>/`.
//!
//! A plugin's package is its folder without its development files (see [`DEVELOPMENT`]). A
//! plugin with code of its own in `backend/` (a cargo package of the workspace) gets it
//! compiled to the `entry` its manifest names, with `{target}` and `{exe}` filled in for
//! this machine. Nothing here knows any plugin by name.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::shell::{repo_root, run};

/// Where the packages are assembled, relative to the repository.
pub const OUTPUT: &str = "target/bundled-plugins";
/// The list of shipped plugins, relative to the repository.
const LIST: &str = "crates/app/devforge-desktop/bundled-plugins.toml";
/// Files and folders of a plugin's folder that are for building it, not part of its package.
pub const DEVELOPMENT: &[&str] = &[
    "backend",
    "node_modules",
    "scripts",
    "test",
    "package.json",
    "tsconfig.json",
    ".gitignore",
];

pub fn run_command(args: &[String]) -> Result<(), String> {
    let release = match args {
        [] => false,
        [flag] if flag == "--release" => true,
        _ => return Err("usage: cargo xtask bundle-plugins [--release]".into()),
    };
    let root = repo_root();
    let list = read_list(&root.join(LIST))?;
    let output = root.join(OUTPUT);
    if output.exists() {
        fs::remove_dir_all(&output)
            .map_err(|e| format!("cannot clear {}: {e}", output.display()))?;
    }
    for folder in list {
        let source = root.join("plugins").join(&folder);
        let manifest = read_manifest(&source)?;
        let target = output.join(&manifest.id);
        copy_package(&source, &target)?;
        if source.join("backend/Cargo.toml").is_file() {
            build_backend(&root, &source, &manifest, &target, release)?;
        }
        println!("bundled {} -> {}", folder, target.display());
    }
    Ok(())
}

fn read_list(path: &Path) -> Result<Vec<String>, String> {
    #[derive(serde::Deserialize)]
    struct List {
        plugins: Vec<String>,
    }
    let text =
        fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let list: List = toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(list.plugins)
}

/// What bundling needs of a plugin's manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageManifest {
    pub id: String,
    pub entry: Option<String>,
}

fn read_manifest(folder: &Path) -> Result<PackageManifest, String> {
    let path = folder.join("plugin.toml");
    let text =
        fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    parse_manifest(&text).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn parse_manifest(text: &str) -> Result<PackageManifest, String> {
    let value: toml::Value = toml::from_str(text).map_err(|e| e.to_string())?;
    let plugin = value.get("plugin").ok_or("no [plugin] table")?;
    let id = plugin
        .get("id")
        .and_then(toml::Value::as_str)
        .ok_or("no plugin.id")?
        .to_string();
    let entry = plugin
        .get("entry")
        .and_then(toml::Value::as_str)
        .map(ToString::to_string);
    Ok(PackageManifest { id, entry })
}

/// Copies `source` to `target`, leaving out development files at its top.
fn copy_package(source: &Path, target: &Path) -> Result<(), String> {
    fs::create_dir_all(target).map_err(|e| format!("cannot create {}: {e}", target.display()))?;
    let entries =
        fs::read_dir(source).map_err(|e| format!("cannot read {}: {e}", source.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        if DEVELOPMENT.contains(&name.to_string_lossy().as_ref()) {
            continue;
        }
        copy_tree(&entry.path(), &target.join(&name))?;
    }
    Ok(())
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    if from.is_dir() {
        fs::create_dir_all(to).map_err(|e| format!("cannot create {}: {e}", to.display()))?;
        let entries =
            fs::read_dir(from).map_err(|e| format!("cannot read {}: {e}", from.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| e.to_string())?;
            copy_tree(&entry.path(), &to.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        fs::copy(from, to)
            .map(drop)
            .map_err(|e| format!("cannot copy {}: {e}", from.display()))
    }
}

/// The triple this machine builds for.
fn host_triple() -> Result<String, String> {
    let output = Command::new("rustc")
        .arg("-vV")
        .output()
        .map_err(|e| format!("cannot run rustc: {e}"))?;
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("host: ").map(ToString::to_string))
        .ok_or_else(|| "rustc did not name its host".into())
}

/// `entry` with `{target}` and `{exe}` filled in.
pub fn resolve_entry(entry: &str, triple: &str, exe: &str) -> String {
    entry.replace("{target}", triple).replace("{exe}", exe)
}

fn cargo_package_name(backend: &Path) -> Result<String, String> {
    let path = backend.join("Cargo.toml");
    let text =
        fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let value: toml::Value =
        toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    value
        .get("package")
        .and_then(|p| p.get("name"))
        .and_then(toml::Value::as_str)
        .map(ToString::to_string)
        .ok_or_else(|| format!("{}: no package.name", path.display()))
}

/// Builds the plugin's `backend/` and puts the executable at the manifest's `entry`.
fn build_backend(
    root: &Path,
    source: &Path,
    manifest: &PackageManifest,
    target: &Path,
    release: bool,
) -> Result<(), String> {
    let entry = manifest
        .entry
        .as_deref()
        .ok_or_else(|| format!("{}: backend/ but no plugin.entry", manifest.id))?;
    let package = cargo_package_name(&source.join("backend"))?;
    let mut args = vec!["build", "--quiet", "-p", package.as_str()];
    if release {
        args.push("--release");
    }
    run("cargo", &args)?;
    let resolved = resolve_entry(entry, &host_triple()?, std::env::consts::EXE_SUFFIX);
    let built_name = Path::new(&resolved)
        .file_name()
        .ok_or_else(|| format!("{}: entry {entry} names no file", manifest.id))?;
    let built: PathBuf = root
        .join("target")
        .join(if release { "release" } else { "debug" })
        .join(built_name);
    let destination = target.join(&resolved);
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    fs::copy(&built, &destination)
        .map(drop)
        .map_err(|e| format!("cannot copy {}: {e}", built.display()))
}

#[cfg(test)]
#[path = "bundle_test.rs"]
mod tests;
