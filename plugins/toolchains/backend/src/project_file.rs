//! `.devforge/toolchains.toml`, where a project keeps which toolchains it uses: one table per
//! kind, `[python] version = "3.12.4"` and the `vendor` where there are several. It goes with the
//! project, so nothing in it is about this computer: which of two folders with the same version
//! is meant stays in the registry.
//!
//! The rest of the file, its comments too, stays as it was written.

use std::path::Path;

use devforge_base::{Error, Result};
use toml_edit::{DocumentMut, Item, Table, value};

use crate::model::{Toolchain, ToolchainKind};
use crate::project::PROJECT_FILE;

/// The version `toolchain` is asked for by: without what tells apart builds of the same one,
/// which another computer may not have.
fn version(toolchain: &Toolchain) -> String {
    let version = toolchain.version.to_string();
    if toolchain.version.is_pre_release() {
        return version;
    }
    version.split('+').next().unwrap_or_default().to_string()
}

/// Writes that `project` uses `toolchain` of `kind`, and answers the version written; none takes
/// what it says of the kind out.
/// Errors: `toolchains.project-file-invalid`, `toolchains.project-file-unwritable` (`file`,
/// `reason`).
pub fn write(
    project: &Path,
    kind: &ToolchainKind,
    toolchain: Option<&Toolchain>,
) -> Result<Option<String>> {
    let written = toolchain.map(version);
    let path = project.join(PROJECT_FILE);
    let error = |code: &'static str, reason: String| {
        Error::new(code)
            .with("file", PROJECT_FILE)
            .with("reason", reason)
    };
    let unwritable = |e: std::io::Error| error("toolchains.project-file-unwritable", e.to_string());
    let before = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(unwritable(e)),
    };
    let mut document: DocumentMut = before.parse().map_err(|e: toml_edit::TomlError| {
        error("toolchains.project-file-invalid", e.to_string())
    })?;
    match toolchain {
        Some(toolchain) => {
            let entry = document
                .entry(kind.as_str())
                .or_insert_with(|| Item::Table(Table::new()));
            let Some(table) = entry.as_table_like_mut() else {
                let reason = format!("{kind} is not a table");
                return Err(error("toolchains.project-file-invalid", reason));
            };
            table.insert("version", value(version(toolchain)));
            match &toolchain.vendor {
                Some(vendor) => table.insert("vendor", value(vendor.as_str())),
                None => table.remove("vendor"),
            };
        }
        None => {
            document.remove(kind.as_str());
        }
    }
    let after = document.to_string();
    if after == before {
        return Ok(written);
    }
    if after.trim().is_empty() {
        std::fs::remove_file(&path).map_err(unwritable)?;
        return Ok(written);
    }
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(unwritable)?;
    }
    std::fs::write(&path, after).map_err(unwritable)?;
    Ok(written)
}

#[cfg(test)]
#[path = "project_file_test.rs"]
mod tests;
