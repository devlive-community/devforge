//! What the plugin downloads the first time it is needed: Pyright, the language server, from
//! npm, and debugpy, the debugger, from PyPI. Both are the same for every system. They are
//! checked against the checksums published there and unpacked into the plugin's data folder.

use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use devforge_base::{Error, Result};
use serde_json::{Value, json};

/// A package to download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Package {
    pub name: &'static str,
    pub version: &'static str,
    pub url: &'static str,
    algorithm: &'static str,
    checksum: &'static str,
    /// Its size as downloaded, to show; the user is asked first.
    size: u64,
    /// What it is for, by the key of a text.
    why: &'static str,
    /// The setting that names one of the user's own instead.
    setting: Option<&'static str>,
    /// The file that must be in it, from its folder.
    entry: &'static str,
}

pub const PYRIGHT: Package = Package {
    name: "pyright",
    version: "1.1.410",
    url: "https://registry.npmjs.org/pyright/-/pyright-1.1.410.tgz",
    algorithm: "sha512",
    checksum: "dc898457717760f309643c26a2ebca8f762dc64c3f69d6451a5b0eb0d2a24be07ded387887b4c512514aa411bf8f59eac7a91714f4239f3394fb34c13a4922da",
    size: 4_087_537,
    why: "download.pyright",
    setting: Some("python.server"),
    entry: "package/langserver.index.js",
};

pub const DEBUGPY: Package = Package {
    name: "debugpy",
    version: "1.8.21",
    url: "https://files.pythonhosted.org/packages/95/51/67e7cf11a53e40694f720457d5b3a1cdaaa3d5a9a633e482f225456b93ff/debugpy-1.8.21-py2.py3-none-any.whl",
    algorithm: "sha256",
    checksum: "b1e37d333663c8851516a47364ef473da127f9caebe4417e6df6f5825a7e9a92",
    size: 5_352_888,
    why: "download.debugpy",
    setting: None,
    entry: "debugpy/__main__.py",
};

impl Package {
    /// Where it is unpacked below the plugin's data folder `data`.
    fn folder(&self, data: &Path) -> PathBuf {
        data.join(self.name).join(self.version)
    }

    /// Its main file, once it is unpacked.
    pub fn installed(&self, data: &Path) -> Option<PathBuf> {
        Some(self.folder(data).join(self.entry)).filter(|entry| entry.is_file())
    }

    /// As the user is asked about it; `wanted` when they wait for it.
    pub fn component(&self, wanted: bool) -> devforge_process_sdk::Component {
        devforge_process_sdk::Component {
            name: self.name.into(),
            version: Some(self.version.into()),
            license: Some("MIT".into()),
            why: Some(self.why.into()),
            size: Some(self.size),
            setting: self.setting.map(Into::into),
            wanted,
            ..devforge_process_sdk::Component::default()
        }
    }

    pub fn checksum(&self) -> Value {
        json!({ "algorithm": self.algorithm, "value": self.checksum })
    }

    /// What the downloaded file is called.
    pub fn file(&self) -> &'static str {
        self.url.rsplit('/').next().unwrap_or(self.name)
    }

    /// Unpacks `file` below `data`; the folder is there only once all of it is.
    pub fn unpack(&self, file: &Path, data: &Path) -> Result<()> {
        let folder = self.folder(data);
        let part = data.join(self.name).join(format!("{}.part", self.version));
        if part.exists() {
            fs::remove_dir_all(&part).map_err(|e| io_error(&e))?;
        }
        fs::create_dir_all(&part).map_err(|e| io_error(&e))?;
        let archive = io::BufReader::new(fs::File::open(file).map_err(|e| io_error(&e))?);
        if self.url.ends_with(".tgz") {
            let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(archive));
            for entry in archive.entries().map_err(broken)? {
                let mut entry = entry.map_err(broken)?;
                // Packages hold plain files; nothing else is taken from one.
                if entry.header().entry_type().is_file() {
                    let path = entry.path().map_err(broken)?.into_owned();
                    put(&part, &path, &mut entry)?;
                }
            }
        } else {
            let mut archive = zip::ZipArchive::new(archive).map_err(broken)?;
            for index in 0..archive.len() {
                let mut entry = archive.by_index(index).map_err(broken)?;
                if entry.is_file() {
                    let path = PathBuf::from(entry.name().map_err(broken)?.into_owned());
                    put(&part, &path, &mut entry)?;
                }
            }
        }
        if !part.join(self.entry).is_file() {
            return Err(broken(self.entry));
        }
        if folder.exists() {
            fs::remove_dir_all(&folder).map_err(|e| io_error(&e))?;
        }
        fs::rename(&part, &folder).map_err(|e| io_error(&e))
    }
}

/// Writes `content` to `path` of an archive below `folder`.
fn put(folder: &Path, path: &Path, content: &mut impl Read) -> Result<()> {
    if !path.components().all(|c| matches!(c, Component::Normal(_))) {
        return Err(broken(path.display()));
    }
    let to = folder.join(path);
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(|e| io_error(&e))?;
    }
    let mut out = fs::File::create(&to).map_err(|e| io_error(&e))?;
    io::copy(content, &mut out).map_err(|e| io_error(&e))?;
    Ok(())
}

pub fn io_error(error: &io::Error) -> Error {
    Error::new("python.io").with("reason", error.to_string())
}

fn broken(reason: impl ToString) -> Error {
    Error::new("python.download-broken").with("reason", reason.to_string())
}

#[cfg(test)]
#[path = "tools_test.rs"]
mod tests;
