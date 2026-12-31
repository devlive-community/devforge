//! The crates a project uses, as its `Cargo.lock` names them, where Cargo keeps their sources;
//! and the standard library, where its sources are installed.

use std::path::{Path, PathBuf};

use devforge_native::libraries::{answer, named};
use devforge_native::sdk;
use serde_json::Value;

/// The crates of registries `lock` (the text of a `Cargo.lock`) names, with their versions.
pub fn locked(lock: &str) -> Vec<(String, String)> {
    let Ok(lock) = lock.parse::<toml::Table>() else {
        return Vec::new();
    };
    let packages = lock.get("package").and_then(toml::Value::as_array);
    let packages = packages.into_iter().flatten().filter(|package| {
        let source = package.get("source").and_then(toml::Value::as_str);
        source
            .is_some_and(|source| source.starts_with("registry+") || source.starts_with("sparse+"))
    });
    packages
        .filter_map(|package| {
            let text = |key: &str| Some(package.get(key)?.as_str()?.to_string());
            Some((text("name")?, text("version")?))
        })
        .collect()
}

/// The libraries of the project at `root`: `home` is Cargo's folder, `rustc` its compiler.
pub fn libraries(root: &Path, home: Option<&Path>, rustc: Option<&Path>) -> Value {
    let registries: Vec<PathBuf> = home
        .and_then(|home| std::fs::read_dir(home.join("registry").join("src")).ok())
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    let mut found = Vec::new();
    let sysroot = rustc.and_then(|rustc| sdk::ask(rustc, &["--print", "sysroot"]));
    let own = sysroot.map(|sysroot| {
        let sources = Path::new(&sysroot).join("lib/rustlib/src/rust/library");
        ("std".to_string(), sources)
    });
    for lock in named(root, "Cargo.lock") {
        let text = std::fs::read_to_string(lock).unwrap_or_default();
        for (name, version) in locked(&text) {
            let folder = format!("{name}-{version}");
            let kept = registries.iter().map(|registry| registry.join(&folder));
            if let Some(kept) = kept.into_iter().find(|kept| kept.is_dir()) {
                found.push((format!("{name} {version}"), kept));
            }
        }
    }
    answer(own, found)
}

#[cfg(test)]
#[path = "libraries_test.rs"]
mod tests;
