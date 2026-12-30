//! What the plugins share that run JavaScript of a project: the Node.js it uses (see [`node`]),
//! tools it brings, kept loaded (see [`worker`]), and asking the user before one of those runs
//! (see [`tool`]). Each plugin asks for its own tool and keeps its own answers.

pub mod consent;
pub mod node;
pub mod tool;
pub mod worker;

use std::path::{Path, PathBuf};

/// The script `name`, written to `data`.
pub fn keep(data: &Path, name: &str, script: &str) -> std::io::Result<PathBuf> {
    let file = data.join(name);
    if std::fs::read_to_string(&file).ok().as_deref() != Some(script) {
        std::fs::create_dir_all(data)?;
        std::fs::write(&file, script)?;
    }
    Ok(file)
}
