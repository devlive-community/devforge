//! Unpacking downloaded archives (`.tar.gz`, `.tgz`, `.zip`) into a folder.
//!
//! Every entry must land inside that folder: absolute paths and `..` are refused, and so are
//! links that point out of it. Programs carry relative links (a JDK's `legal` files, a macOS
//! bundle's `Contents/MacOS`), so links inside the folder are kept where the system has them.
//!
//! Errors: `download.archive-unsupported` (`name`), `download.archive-invalid` (`reason`),
//! `download.archive-entry` (`path`), `download.io` (`path`, `reason`) and
//! `task.cancelled` when `cancelled` says so between entries.

use std::fs::{self, File};
use std::io::{self, BufReader, Read};
use std::path::{Component, Path, PathBuf};

use devforge_base::{Error, Result};

/// The kinds of archive programs come in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    TarGz,
    Zip,
}

impl Format {
    /// The format of a file named `name`.
    pub fn of(name: &str) -> Result<Self> {
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
            Ok(Self::TarGz)
        } else if lower.ends_with(".zip") {
            Ok(Self::Zip)
        } else {
            Err(Error::new("download.archive-unsupported").with("name", name))
        }
    }
}

/// What went wrong with the file at `path`.
pub fn io_error(path: &Path, error: &io::Error) -> Error {
    Error::new("download.io")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

fn invalid(reason: impl ToString) -> Error {
    Error::new("download.archive-invalid").with("reason", reason.to_string())
}

fn bad_entry(name: &str) -> Error {
    Error::new("download.archive-entry").with("path", name)
}

/// `name` as a path inside the folder: relative, plain parts only (`.` dropped).
fn relative(name: &str) -> Result<PathBuf> {
    let mut path = PathBuf::new();
    for part in Path::new(&name.replace('\\', "/")).components() {
        match part {
            Component::Normal(part) => path.push(part),
            Component::CurDir => {}
            _ => return Err(bad_entry(name)),
        }
    }
    Ok(path)
}

/// Whether a link at `entry` (relative to the folder) pointing at `target` stays inside it.
fn link_stays_inside(entry: &Path, target: &str) -> bool {
    let target = Path::new(target);
    if target.has_root() {
        return false;
    }
    let mut depth: Vec<&std::ffi::OsStr> = entry
        .parent()
        .map(|parent| {
            parent
                .components()
                .filter_map(|c| match c {
                    Component::Normal(part) => Some(part),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    for part in target.components() {
        match part {
            Component::Normal(part) => depth.push(part),
            Component::CurDir => {}
            Component::ParentDir => {
                if depth.pop().is_none() {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}

/// Unpacks `file` (of `format`) into `dir`, which is created if needed.
pub fn unpack(file: &Path, format: Format, dir: &Path, cancelled: &dyn Fn() -> bool) -> Result<()> {
    fs::create_dir_all(dir).map_err(|e| io_error(dir, &e))?;
    let reader = BufReader::new(File::open(file).map_err(|e| io_error(file, &e))?);
    match format {
        Format::TarGz => unpack_tar(reader, dir, cancelled),
        Format::Zip => unpack_zip(reader, dir, cancelled),
    }
}

fn check(cancelled: &dyn Fn() -> bool) -> Result<()> {
    if cancelled() {
        Err(Error::new("task.cancelled"))
    } else {
        Ok(())
    }
}

/// Refuses `name` when a folder on its way is a link: what is written through a link could land
/// anywhere the link leads.
fn plain_way(dir: &Path, name: &Path) -> Result<()> {
    let mut path = dir.to_path_buf();
    let parts: Vec<_> = name.components().collect();
    for part in parts.iter().take(parts.len().saturating_sub(1)) {
        path.push(part);
        if fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return Err(bad_entry(&name.display().to_string()));
        }
    }
    Ok(())
}

fn make_parent(path: &Path) -> Result<()> {
    match path.parent() {
        Some(parent) => fs::create_dir_all(parent).map_err(|e| io_error(parent, &e)),
        None => Ok(()),
    }
}

fn write_file(dir: &Path, name: &Path, reader: &mut dyn Read, mode: Option<u32>) -> Result<()> {
    let path = dir.join(name);
    make_parent(&path)?;
    let mut out = File::create(&path).map_err(|e| io_error(&path, &e))?;
    io::copy(reader, &mut out).map_err(|e| io_error(&path, &e))?;
    drop(out);
    set_mode(&path, mode)
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: Option<u32>) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let executable = mode.is_some_and(|mode| mode & 0o111 != 0);
    let mode = if executable { 0o755 } else { 0o644 };
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).map_err(|e| io_error(path, &e))
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: Option<u32>) -> Result<()> {
    Ok(())
}

/// Makes the link `name` → `target`, once checked to stay inside `dir`.
fn write_link(dir: &Path, name: &Path, target: &str) -> Result<()> {
    if !link_stays_inside(name, target) {
        return Err(bad_entry(&name.display().to_string()));
    }
    let path = dir.join(name);
    make_parent(&path)?;
    link(target, &path)
}

#[cfg(unix)]
fn link(target: &str, path: &Path) -> Result<()> {
    std::os::unix::fs::symlink(target, path).map_err(|e| io_error(path, &e))
}

#[cfg(not(unix))]
fn link(target: &str, path: &Path) -> Result<()> {
    // No links without extra rights: a copy of what it points at, when that is a file already
    // unpacked; otherwise the entry is left out.
    let source = path
        .parent()
        .map(|parent| parent.join(target))
        .unwrap_or_else(|| PathBuf::from(target));
    if source.is_file() {
        fs::copy(&source, path).map_err(|e| io_error(path, &e))?;
    }
    Ok(())
}

fn unpack_tar(reader: impl Read, dir: &Path, cancelled: &dyn Fn() -> bool) -> Result<()> {
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(reader));
    for entry in archive.entries().map_err(invalid)? {
        check(cancelled)?;
        let mut entry = entry.map_err(invalid)?;
        let raw = entry
            .path()
            .map_err(invalid)?
            .to_string_lossy()
            .into_owned();
        let kind = entry.header().entry_type();
        if kind.is_pax_global_extensions() || kind.is_pax_local_extensions() {
            continue;
        }
        let name = relative(&raw)?;
        if name.as_os_str().is_empty() {
            continue;
        }
        plain_way(dir, &name)?;
        if kind.is_dir() {
            let path = dir.join(&name);
            fs::create_dir_all(&path).map_err(|e| io_error(&path, &e))?;
        } else if kind.is_file() {
            let mode = entry.header().mode().ok();
            write_file(dir, &name, &mut entry, mode)?;
        } else if kind.is_symlink() {
            let target = entry
                .link_name()
                .map_err(invalid)?
                .ok_or_else(|| bad_entry(&raw))?
                .to_string_lossy()
                .into_owned();
            write_link(dir, &name, &target)?;
        } else if kind.is_hard_link() {
            let target = entry
                .link_name()
                .map_err(invalid)?
                .ok_or_else(|| bad_entry(&raw))?
                .to_string_lossy()
                .into_owned();
            let source = relative(&target)?;
            plain_way(dir, &source)?;
            let source = dir.join(source);
            let path = dir.join(&name);
            make_parent(&path)?;
            fs::copy(&source, &path).map_err(|e| io_error(&path, &e))?;
        } else {
            return Err(bad_entry(&raw));
        }
    }
    Ok(())
}

fn unpack_zip(
    reader: impl Read + io::Seek,
    dir: &Path,
    cancelled: &dyn Fn() -> bool,
) -> Result<()> {
    let mut zip = zip::ZipArchive::new(reader).map_err(invalid)?;
    for index in 0..zip.len() {
        check(cancelled)?;
        let mut entry = zip.by_index(index).map_err(invalid)?;
        let raw = entry.name().map_err(invalid)?.into_owned();
        let name = relative(raw.trim_end_matches('/'))?;
        if name.as_os_str().is_empty() {
            continue;
        }
        plain_way(dir, &name)?;
        if entry.is_dir() {
            let path = dir.join(&name);
            fs::create_dir_all(&path).map_err(|e| io_error(&path, &e))?;
        } else if entry.is_symlink() {
            let mut target = String::new();
            entry.read_to_string(&mut target).map_err(invalid)?;
            write_link(dir, &name, &target)?;
        } else {
            let mode = entry.unix_mode();
            write_file(dir, &name, &mut entry, mode)?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "archive_test.rs"]
mod tests;
