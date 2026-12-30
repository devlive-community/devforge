//! A file to download, and where it is once it is there.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_process_sdk::{Component, DownloadRequest, Host};
use serde_json::json;

use crate::archive::{self, Format, io_error};

/// A release of a program, for this system.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Package {
    /// What its makers call it; also its folder and its task.
    pub name: String,
    pub version: String,
    /// An SPDX expression.
    pub license: Option<String>,
    /// What it is for: a text of the plugin, by key.
    pub why: String,
    /// The setting that names one of the user's own instead.
    pub setting: Option<String>,
    pub url: String,
    /// The SHA-256 its makers publish, in hex.
    pub sha256: String,
    pub size: Option<u64>,
    /// The file it is about, from the folder it is unpacked into. The one folder all of an
    /// archive is in, if there is one, is left out.
    pub entry: String,
}

impl Package {
    fn component(&self, wanted: bool) -> Component {
        Component {
            name: self.name.clone(),
            version: Some(self.version.clone()),
            license: self.license.clone(),
            why: Some(self.why.clone()),
            urls: vec![self.url.clone()],
            size: self.size,
            setting: self.setting.clone(),
            wanted,
        }
    }

    /// The file `entry` of any version of `name` below `data`, the last by name.
    pub fn here(data: &Path, name: &str, entry: &str) -> Option<PathBuf> {
        let versions = fs::read_dir(data.join(name)).ok()?.flatten();
        let mut found: Vec<PathBuf> = versions
            .filter(|version| !version.file_name().to_string_lossy().ends_with(".part"))
            .map(|version| version.path().join(entry))
            .filter(|entry| entry.is_file())
            .collect();
        found.sort();
        found.pop()
    }

    /// Asks the user, then downloads it as a task they see, into the folder `data`; answers its
    /// entry. `wanted` when they wait for it: they are then asked again after declining.
    pub fn fetch(&self, host: &Host, data: &Path, wanted: bool) -> Result<PathBuf> {
        allowed(host, self.component(wanted))?;
        self.download(host, data)
    }

    /// As [`Self::fetch`], for one the user agreed to already.
    pub fn download(&self, host: &Host, data: &Path) -> Result<PathBuf> {
        Self::download_found(host, &self.name, data, || Ok(self.clone()))
    }

    /// As [`Self::download`], for one that `find` looks up first, as part of the task `name`: the
    /// user sees why it was not found, and can start it again.
    pub fn download_found(
        host: &Host,
        name: &str,
        data: &Path,
        find: impl FnOnce() -> Result<Self>,
    ) -> Result<PathBuf> {
        let params = json!({ "name": name });
        let task = host.start_retryable_task(name, "task.prepare", params, true)?;
        let fetched = || -> Result<PathBuf> {
            let found = find()?;
            task.progress(None, Some("task.prepare.download"))?;
            let done = host.download(&DownloadRequest {
                url: found.url.clone(),
                path: format!("downloads/{}", found.file()),
                checksum: Some(json!({ "algorithm": "sha256", "value": found.sha256 })),
                size: found.size,
                task: Some(name.into()),
                component: Some(found.component(false)),
                asked: true,
                ..DownloadRequest::default()
            })?;
            task.progress(None, Some("task.prepare.unpack"))?;
            let file = Path::new(&done.path);
            let unpacked = found.unpack(file, data);
            let _ = fs::remove_file(file);
            unpacked
        }();
        let _ = match &fetched {
            Ok(_) => task.succeed(),
            Err(error) => task.fail(error),
        };
        fetched
    }

    fn file(&self) -> &str {
        self.url.rsplit('/').next().unwrap_or(&self.name)
    }

    /// Unpacks `file` below `data`; its folder is there only once all of it is.
    pub fn unpack(&self, file: &Path, data: &Path) -> Result<PathBuf> {
        let folder = data.join(&self.name).join(&self.version);
        let part = data.join(&self.name).join(format!("{}.part", self.version));
        clear(&part)?;
        fs::create_dir_all(&part).map_err(|e| io_error(&part, &e))?;
        match format(file)? {
            Some(format) => archive::unpack(file, format, &part, &|| false)?,
            None => {
                let to = part.join(&self.entry);
                fs::copy(file, &to).map_err(|e| io_error(&to, &e))?;
            }
        }
        let inner = only_folder(&part);
        let whole = if part.join(&self.entry).is_file() {
            &part
        } else {
            inner.as_ref().unwrap_or(&part)
        };
        if !whole.join(&self.entry).is_file() {
            return Err(Error::new("download.archive-invalid").with("reason", self.entry.as_str()));
        }
        clear(&folder)?;
        fs::rename(whole, &folder).map_err(|e| io_error(&folder, &e))?;
        clear(&part)?;
        Ok(folder.join(&self.entry))
    }
}

/// Asks the user whether `component` may be downloaded; an error when not.
pub fn allowed(host: &Host, component: Component) -> Result<()> {
    let name = component.name.clone();
    if host.allow(&[component])?.contains(&true) {
        return Ok(());
    }
    Err(Error::new("download.declined").with("name", name))
}

fn clear(folder: &Path) -> Result<()> {
    if folder.exists() {
        fs::remove_dir_all(folder).map_err(|e| io_error(folder, &e))?;
    }
    Ok(())
}

/// What kind of archive `file` is, by what it begins with; none for a plain file.
fn format(file: &Path) -> Result<Option<Format>> {
    let mut start = Vec::new();
    fs::File::open(file)
        .and_then(|file| file.take(4).read_to_end(&mut start))
        .map_err(|e| io_error(file, &e))?;
    Ok(match start.as_slice() {
        [0x50, 0x4b, 3, 4] => Some(Format::Zip),
        [0x1f, 0x8b, ..] => Some(Format::TarGz),
        _ => None,
    })
}

/// The folder that is all there is in `folder`.
fn only_folder(folder: &Path) -> Option<PathBuf> {
    let mut entries = fs::read_dir(folder).ok()?.flatten();
    let (first, more) = (entries.next()?.path(), entries.next());
    (more.is_none() && first.is_dir()).then_some(first)
}

/// The tag of the last release of `repository` (`owner/name`) on GitHub, from its feed: unlike its
/// API that has no small limit for all who share an address. The manifest grants `github.com`.
pub fn latest_release(host: &Host, repository: &str) -> Result<String> {
    let url = format!("https://github.com/{repository}/releases.atom");
    let read = host.fetch(&url, None)?;
    let tag = first_tag(&read.text).filter(|_| read.status == 200);
    tag.ok_or_else(|| {
        Error::new("download.http-status")
            .with("status", read.status.to_string())
            .with("url", url)
    })
}

/// The tag of the first entry of the feed of releases `feed`.
fn first_tag(feed: &str) -> Option<String> {
    let (_, entry) = feed.split_once("<id>tag:github.com,2008:Repository/")?;
    let (_, tag) = entry.split_once("</id>")?.0.split_once('/')?;
    Some(tag.to_string())
}

#[cfg(test)]
#[path = "package_test.rs"]
mod tests;
