//! Putting a downloaded release in place of the running application.

use std::fs;
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};

use crate::release::{Format, Release};

/// How the running application is installed, and so what an update replaces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Installation {
    /// An application bundle (macOS): the `*.app` folder.
    MacApp(PathBuf),
    /// Installed by an installer (Windows): its executable.
    Windows(PathBuf),
    /// An AppImage (Linux): the file.
    AppImage(PathBuf),
    /// Run from a build folder, or installed by a package manager: updates come from
    /// elsewhere.
    Unmanaged,
}

impl Installation {
    /// What `exe` (the running executable) on `os` is; `appimage` is the `APPIMAGE` the
    /// AppImage runtime sets.
    pub fn detect(os: &str, exe: &Path, appimage: Option<PathBuf>) -> Self {
        if let Some(file) = appimage.filter(|f| f.is_absolute()) {
            return Self::AppImage(file);
        }
        let built = exe.components().any(|c| c.as_os_str() == "target")
            && exe
                .parent()
                .and_then(Path::file_name)
                .is_some_and(|dir| dir == "debug" || dir == "release");
        if built {
            return Self::Unmanaged;
        }
        match os {
            "macos" => exe
                .ancestors()
                .nth(3)
                .filter(|bundle| bundle.extension().is_some_and(|e| e == "app"))
                .map_or(Self::Unmanaged, |bundle| Self::MacApp(bundle.to_path_buf())),
            "windows" => Self::Windows(exe.to_path_buf()),
            _ => Self::Unmanaged,
        }
    }

    /// The release format that updates it, if one does.
    pub fn format(&self) -> Option<Format> {
        match self {
            Self::MacApp(_) => Some(Format::MacApp),
            Self::Windows(_) => Some(Format::WindowsInstaller),
            Self::AppImage(_) => Some(Format::AppImage),
            Self::Unmanaged => None,
        }
    }
}

fn io_error(path: &Path, error: &std::io::Error) -> Error {
    Error::new("update.io")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

/// Unpacks `bytes` of `release` into `dir/<version>` (emptied first) and returns what [`apply`]
/// puts in place: the `*.app` bundle, the installer or the AppImage.
pub fn stage(release: &Release, bytes: &[u8], dir: &Path) -> Result<PathBuf> {
    let into = dir.join(release.version.to_string());
    if into.exists() {
        fs::remove_dir_all(&into).map_err(|e| io_error(&into, &e))?;
    }
    fs::create_dir_all(&into).map_err(|e| io_error(&into, &e))?;
    match release.format {
        Format::MacApp => {
            let invalid =
                |reason: String| Error::new("update.archive-invalid").with("reason", reason);
            let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
            archive.set_preserve_mtime(true);
            archive.unpack(&into).map_err(|e| invalid(e.to_string()))?;
            let bundles: Vec<PathBuf> = fs::read_dir(&into)
                .map_err(|e| io_error(&into, &e))?
                .filter_map(|entry| entry.ok().map(|e| e.path()))
                .filter(|path| path.is_dir() && path.extension().is_some_and(|e| e == "app"))
                .collect();
            match bundles.as_slice() {
                [bundle] => Ok(bundle.clone()),
                _ => Err(invalid("expected one .app bundle".to_string())),
            }
        }
        Format::WindowsInstaller | Format::AppImage => {
            let file = into.join(release.file_name());
            fs::write(&file, bytes).map_err(|e| io_error(&file, &e))?;
            Ok(file)
        }
    }
}

/// What the application does once an update is applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Applied {
    /// The new version is in place: start it.
    Restart,
    /// An installer runs and starts it: just quit.
    Quit,
}

/// Puts `staged` (from [`stage`]) in place of `installation`. A bundle or AppImage is copied
/// beside the old one first and swapped by renames, so a failure leaves the old one working;
/// an installer is started for the user to finish once the application quits.
pub fn apply(installation: &Installation, staged: &Path) -> Result<Applied> {
    match installation {
        Installation::MacApp(bundle) => {
            let fresh = sibling(bundle, "new");
            let old = sibling(bundle, "old");
            for leftover in [&fresh, &old] {
                if leftover.exists() {
                    fs::remove_dir_all(leftover).map_err(|e| io_error(leftover, &e))?;
                }
            }
            copy_tree(staged, &fresh)?;
            fs::rename(bundle, &old).map_err(|e| io_error(bundle, &e))?;
            if let Err(error) = fs::rename(&fresh, bundle) {
                let _ = fs::rename(&old, bundle);
                return Err(io_error(bundle, &error));
            }
            let _ = fs::remove_dir_all(&old);
            Ok(Applied::Restart)
        }
        Installation::AppImage(file) => {
            let fresh = sibling(file, "new");
            fs::copy(staged, &fresh).map_err(|e| io_error(&fresh, &e))?;
            make_executable(&fresh)?;
            fs::rename(&fresh, file).map_err(|e| io_error(file, &e))?;
            Ok(Applied::Restart)
        }
        Installation::Windows(_) => {
            std::process::Command::new(staged)
                .spawn()
                .map_err(|e| io_error(staged, &e))?;
            Ok(Applied::Quit)
        }
        Installation::Unmanaged => Err(Error::new("update.unsupported")),
    }
}

/// `path` with `.<suffix>` appended to its name.
fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{suffix}"));
    path.with_file_name(name)
}

#[cfg(unix)]
fn make_executable(file: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(file, fs::Permissions::from_mode(0o755)).map_err(|e| io_error(file, &e))
}

#[cfg(not(unix))]
fn make_executable(_file: &Path) -> Result<()> {
    Ok(())
}

/// Copies the folder `from` to `to`, keeping permissions and symbolic links.
fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to).map_err(|e| io_error(to, &e))?;
    let permissions = fs::metadata(from)
        .map_err(|e| io_error(from, &e))?
        .permissions();
    for entry in fs::read_dir(from).map_err(|e| io_error(from, &e))? {
        let entry = entry.map_err(|e| io_error(from, &e))?;
        let source = entry.path();
        let target = to.join(entry.file_name());
        let kind = entry.file_type().map_err(|e| io_error(&source, &e))?;
        if kind.is_symlink() {
            copy_link(&source, &target)?;
        } else if kind.is_dir() {
            copy_tree(&source, &target)?;
        } else {
            fs::copy(&source, &target).map_err(|e| io_error(&target, &e))?;
        }
    }
    fs::set_permissions(to, permissions).map_err(|e| io_error(to, &e))
}

#[cfg(unix)]
fn copy_link(source: &Path, target: &Path) -> Result<()> {
    let link = fs::read_link(source).map_err(|e| io_error(source, &e))?;
    std::os::unix::fs::symlink(&link, target).map_err(|e| io_error(target, &e))
}

#[cfg(not(unix))]
fn copy_link(source: &Path, target: &Path) -> Result<()> {
    use std::io::Read;
    let mut bytes = Vec::new();
    fs::File::open(source)
        .and_then(|mut f| f.read_to_end(&mut bytes))
        .map_err(|e| io_error(source, &e))?;
    fs::write(target, bytes).map_err(|e| io_error(target, &e))
}

#[cfg(test)]
#[path = "install_test.rs"]
mod tests;
