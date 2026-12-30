//! The releases of Rust to download, from static.rust-lang.org: each with rustc, Cargo, the
//! standard library, Clippy, rustfmt and rust-analyzer, which are put into one folder here instead
//! of by its install script.

use devforge_base::Error;
use std::fs;
use std::path::Path;
use std::sync::LazyLock;

use devforge_base::Result;
use devforge_fetched::releases::text;
use devforge_fetched::{Release, Releases, Sum};
use devforge_native::sdk::version;

const FROM: &str = "https://static.rust-lang.org/dist";
/// How many of the versions before the last are offered.
const EARLIER: u64 = 20;

pub static RUST: LazyLock<Releases> = LazyLock::new(|| {
    Releases::new(("rust-lang.org", "Rust"), 2, |host| {
        let stable = text(host, &format!("{FROM}/channel-rust-stable.toml"))?;
        Ok(listed(&stable, &here()))
    })
});

/// The target rustc has for this system.
fn here() -> String {
    let system = match std::env::consts::OS {
        "macos" => "apple-darwin",
        "windows" => "pc-windows-msvc",
        _ => "unknown-linux-gnu",
    };
    format!("{}-{system}", std::env::consts::ARCH)
}

/// The stable version its manifest is about, and the first of each line before it.
fn listed(stable: &str, target: &str) -> Vec<Release> {
    let last = stable
        .split_once("[pkg.rust]")
        .and_then(|(_, rest)| version(rest.lines().nth(1)?));
    let Some(last) = last else {
        return Vec::new();
    };
    let minor: u64 = last
        .split('.')
        .nth(1)
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    let earlier = (minor.saturating_sub(EARLIER)..minor).map(|minor| format!("1.{minor}.0"));
    std::iter::once(last)
        .chain(earlier)
        .map(|version| {
            let url = format!("{FROM}/rust-{version}-{target}.tar.gz");
            Release {
                version,
                sum: Sum::At(format!("{url}.sha256")),
                url,
                size: None,
                lts: false,
            }
        })
        .collect()
}

/// Puts the components of the release unpacked in `folder` into one, as its install script does;
/// nothing where there is none.
pub fn assemble(folder: &Path) -> Result<()> {
    let list = folder.join("components");
    let Ok(components) = fs::read_to_string(&list) else {
        return Ok(());
    };
    let failed = |path: &Path, error: &std::io::Error| {
        Error::new("native.io")
            .with("path", path.display().to_string())
            .with("reason", error.to_string())
    };
    for component in components.lines().map(str::trim).filter(|c| !c.is_empty()) {
        let from = folder.join(component);
        // The manual is on the web too, and larger than all the rest.
        if component != "rust-docs" && from.is_dir() {
            merge(&from, folder).map_err(|e| failed(&from, &e))?;
        }
        if from.is_dir() {
            fs::remove_dir_all(&from).map_err(|e| failed(&from, &e))?;
        }
    }
    fs::remove_file(&list).map_err(|e| failed(&list, &e))
}

/// Moves what is in `from` into `to`, folders both have together.
fn merge(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        // Lists what the component brings, for its uninstaller.
        if entry.file_name() == "manifest.in" {
            continue;
        }
        if target.is_dir() && entry.file_type()?.is_dir() {
            merge(&entry.path(), &target)?;
        } else {
            fs::rename(entry.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "releases_test.rs"]
mod tests;
