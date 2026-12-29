//! The files of a project that are its own: not those of dependencies, build output or hidden
//! folders.

use std::path::{Path, PathBuf};

use devforge_base::Result;
use devforge_process_sdk::roots::SKIPPED;

/// More is no project someone wrote.
const MOST_FILES: usize = 100_000;
/// A larger file is generated, or data.
pub const MOST_BYTES: u64 = 2 * 1024 * 1024;

/// The files in and below `root` whose names `accepts` takes, sorted, and whether there were
/// more than are looked at. Links are not followed; `check` stops the walk.
pub fn own(
    root: &Path,
    accepts: impl Fn(&str) -> bool,
    check: &dyn Fn() -> Result<()>,
) -> Result<(Vec<PathBuf>, bool)> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(folder) = pending.pop() {
        check()?;
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if kind.is_dir() {
                if !name.starts_with('.') && !SKIPPED.contains(&name.as_ref()) {
                    pending.push(entry.path());
                }
            } else if kind.is_file() && accepts(&name) {
                if found.len() == MOST_FILES {
                    found.sort();
                    return Ok((found, true));
                }
                found.push(entry.path());
            }
        }
    }
    found.sort();
    Ok((found, false))
}

/// The text of the file at `path`, unless it is too large or gone.
pub fn text(path: &Path) -> Option<String> {
    let data = std::fs::metadata(path).ok()?;
    if data.len() > MOST_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}
