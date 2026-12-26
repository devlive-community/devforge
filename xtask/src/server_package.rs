//! `cargo xtask server-package [--debug] <folder>`: packs `devforge-server` and the shipped
//! plugins into `<folder>/devforge-server-<version>-<os>-<arch>.tar.gz`, for opening projects on
//! that kind of computer. Built for this machine, or for the one `TAURI_ENV_TARGET_TRIPLE`
//! names, as `bundle-plugins` does.

use std::fs;
use std::path::{Path, PathBuf};

use crate::bundle::{self, OUTPUT};
use crate::shell::{repo_root, run};

const USAGE: &str = "usage: cargo xtask server-package [--debug] <folder>";

pub fn run_command(args: &[String]) -> Result<(), String> {
    let (debug, folder) = match args {
        [folder] if !folder.starts_with('-') => (false, folder),
        [flag, folder] if flag == "--debug" => (true, folder),
        _ => return Err(USAGE.into()),
    };
    let out = std::path::absolute(folder).map_err(|e| format!("cannot find {folder}: {e}"))?;
    let root = repo_root();
    let host = bundle::host_triple()?;
    let other = bundle::other_target(std::env::var("TAURI_ENV_TARGET_TRIPLE").ok(), &host);
    let triple = other.clone().unwrap_or(host);
    let name = package_name(env!("CARGO_PKG_VERSION"), &triple)
        .ok_or_else(|| format!("no server for {triple}"))?;

    // All of them: that computer's core downloads none.
    let mut options = vec!["--all".to_string()];
    if !debug {
        options.push("--release".to_string());
    }
    bundle::run_command(&options)?;
    let mut build = vec![
        "build",
        "--quiet",
        "--locked",
        "-p",
        "devforge-desktop",
        "--no-default-features",
        "--bin",
        "devforge-server",
    ];
    if !debug {
        build.push("--release");
    }
    let mut built = root.join("target");
    if let Some(triple) = &other {
        build.extend(["--target", triple.as_str()]);
        built.push(triple);
    }
    run("cargo", &build)?;
    let program = format!("devforge-server{}", bundle::exe_suffix(&triple));
    let built = built
        .join(if debug { "debug" } else { "release" })
        .join(&program);

    // Packed from a folder of its own, so that nothing else gets in.
    let stage = root.join("target/server-package");
    clear(&stage)?;
    bundle::copy_tree(&root.join(OUTPUT), &stage.join("plugins"))?;
    fs::copy(&built, stage.join(&program))
        .map_err(|e| format!("cannot copy {}: {e}", built.display()))?;
    fs::create_dir_all(&out).map_err(|e| format!("cannot create {}: {e}", out.display()))?;
    let file = out.join(name);
    run(
        "tar",
        &[
            "-czf",
            &text(&file),
            "-C",
            &text(&stage),
            &program,
            "plugins",
        ],
    )?;
    println!("packed {}", file.display());
    Ok(())
}

fn text(path: &Path) -> String {
    path.display().to_string()
}

fn clear(folder: &PathBuf) -> Result<(), String> {
    if folder.exists() {
        fs::remove_dir_all(folder)
            .map_err(|e| format!("cannot clear {}: {e}", folder.display()))?;
    }
    fs::create_dir_all(folder).map_err(|e| format!("cannot create {}: {e}", folder.display()))
}

/// The package's file for the computers `triple` names; `None` for those there is none for.
pub fn package_name(version: &str, triple: &str) -> Option<String> {
    let arch = triple.split('-').next()?;
    let os = if triple.contains("-apple-darwin") {
        "macos"
    } else if triple.contains("-linux-") {
        "linux"
    } else {
        return None;
    };
    Some(format!("devforge-server-{version}-{os}-{arch}.tar.gz"))
}

#[cfg(test)]
#[path = "server_package_test.rs"]
mod tests;
