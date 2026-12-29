//! TypeScript's language server: since version 7 the compiler itself is one, a native program
//! that needs no Node.js. npm has it in a package for each system, which is downloaded, checked
//! and unpacked into the plugin's data folder.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_native::chosen;
use serde_json::{Value, json};

/// The version downloaded.
pub const VERSION: &str = "7.0.2";

/// A package of the program, for one system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Package {
    /// The system as npm names it, `darwin-arm64`.
    pub platform: &'static str,
    /// Its size as downloaded, shown before it is.
    pub size: u64,
    /// The SHA-512 of the package as npm publishes it, in hex.
    pub sha512: &'static str,
}

const PACKAGES: &[Package] = &[
    Package {
        platform: "darwin-arm64",
        size: 9_270_373,
        sha512: "828c336abf4cc12fda456a7a7f76b8294ab34630198ceb2618d08ce8b713817ba6f9d05f82c05530df8082f38209b82e5f289c93a2c986906ccf131e6c9f2cc8",
    },
    Package {
        platform: "darwin-x64",
        size: 10_057_523,
        sha512: "499f716489ea02936534673db345b5552b24b5848e7bd705a8d388aa63751acf129a48ca65816dd35ec6e15c0fc404889ce0ee01d6d35bbb1788551ff3ddd180",
    },
    Package {
        platform: "linux-arm64",
        size: 8_900_516,
        sha512: "421e1e538ff2df20e39df8e3c8f62284c8f9fce0c8966b7e073bb5ece23e7e24910d6e7b4265394a237addec4f44d24f294cdc73520d6b535776b27e32a1e351",
    },
    Package {
        platform: "linux-x64",
        size: 9_669_334,
        sha512: "11875fd9c360eeb8025899f109d27e177577f4ef2285bdfb78702ed4b2bca00162ce04d06cf38aef31c75db3edf2b5f6e023aa3835de237b087f47c25c6ec7fc",
    },
    Package {
        platform: "win32-arm64",
        size: 8_900_840,
        sha512: "1b2975572e8eb167ac2f39aaf843f415bedbe0d89de76df602f700d9215c758ade95da4db58145a1f3e39edeb6cbd850cbb553699a7ae480898ee01045a55c21",
    },
    Package {
        platform: "win32-x64",
        size: 9_776_626,
        sha512: "d014371e40071e528b4a9d6a46f7f7494846a46b03ba107f8e0170ef982ecaa6f126a11a4b40b0fd514ef22da71e094953340246d30c47f20100a137113302e2",
    },
];

impl Package {
    /// The package for the system called `os` and `arch` as Rust names them.
    pub fn of(os: &str, arch: &str) -> Result<Self> {
        let system = match os {
            "macos" => "darwin",
            "windows" => "win32",
            other => other,
        };
        let machine = match arch {
            "aarch64" => "arm64",
            "x86_64" => "x64",
            other => other,
        };
        let platform = format!("{system}-{machine}");
        PACKAGES
            .iter()
            .find(|p| p.platform == platform)
            .copied()
            .ok_or_else(|| Error::new("javascript.platform-unsupported").with("platform", platform))
    }

    pub fn current() -> Result<Self> {
        Self::of(std::env::consts::OS, std::env::consts::ARCH)
    }

    pub fn url(&self) -> String {
        let name = format!("typescript-{}", self.platform);
        format!("https://registry.npmjs.org/@typescript/{name}/-/{name}-{VERSION}.tgz")
    }

    /// Where the package is unpacked below the plugin's data folder.
    pub fn folder(&self) -> String {
        format!("typescript/{VERSION}-{}", self.platform)
    }
}

/// The program in an unpacked package at `folder`.
pub fn program(folder: &Path) -> PathBuf {
    folder
        .join("lib")
        .join(if cfg!(windows) { "tsc.exe" } else { "tsc" })
}

/// The program at `path`, which the user chose: itself, or in a folder, that of a package too.
pub fn chosen(path: &Path) -> Option<PathBuf> {
    let packaged = Some(program(path)).filter(|program| program.is_file());
    packaged.or_else(|| chosen::chosen(path, &["tsc"]))
}

/// How the IDE starts the language server `program`.
pub fn answer(program: &Path) -> Value {
    json!({ "command": program, "args": ["--lsp", "--stdio"] })
}

fn io_error(error: &io::Error) -> Error {
    Error::new("javascript.io").with("reason", error.to_string())
}

fn broken(reason: impl ToString) -> Error {
    Error::new("javascript.server-broken").with("reason", reason.to_string())
}

/// Unpacks the npm package `file` into `folder`, which is there only once all of it is.
pub fn unpack(file: &Path, folder: &Path) -> Result<()> {
    let mut name = folder.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    let part = folder.with_file_name(name);
    if part.exists() {
        fs::remove_dir_all(&part).map_err(|e| io_error(&e))?;
    }
    fs::create_dir_all(&part).map_err(|e| io_error(&e))?;
    let reader = io::BufReader::new(fs::File::open(file).map_err(|e| io_error(&e))?);
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(reader));
    for entry in archive.entries().map_err(broken)? {
        let mut entry = entry.map_err(broken)?;
        // Packages hold plain files; nothing else is taken from one.
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = entry.path().map_err(broken)?.into_owned();
        // All of it is in one folder, `package`.
        let inner: PathBuf = path.components().skip(1).collect();
        if inner.as_os_str().is_empty()
            || !path.components().all(|c| matches!(c, Component::Normal(_)))
        {
            return Err(broken(path.display()));
        }
        let to = part.join(inner);
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent).map_err(|e| io_error(&e))?;
        }
        let mut out = fs::File::create(&to).map_err(|e| io_error(&e))?;
        io::copy(&mut entry, &mut out).map_err(|e| io_error(&e))?;
    }
    let program = program(&part);
    if !program.is_file() {
        return Err(broken(program.display()));
    }
    make_runnable(&program)?;
    if folder.exists() {
        fs::remove_dir_all(folder).map_err(|e| io_error(&e))?;
    }
    fs::rename(&part, folder).map_err(|e| io_error(&e))
}

#[cfg(unix)]
fn make_runnable(program: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(program, fs::Permissions::from_mode(0o755)).map_err(|e| io_error(&e))
}

#[cfg(not(unix))]
fn make_runnable(_program: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
#[path = "server_test.rs"]
mod tests;
