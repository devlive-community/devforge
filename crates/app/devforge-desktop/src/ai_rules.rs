//! What a project tells agents about working in it: the text of its `AGENTS.md`, and of those in
//! folders below for the files under them.
//!
//! The root's goes with every task. A folder's goes along once the agent has to do with a file
//! under it, once a run. Files the project keeps home (see [`crate::ai_paths::kept_home`]) are
//! not read.

use std::collections::HashSet;
use std::path::Path;

use devforge_ai::Ignore;
use devforge_ai::model::Block;

use crate::ai_paths::kept_home;

/// The file's name, in any folder.
pub const FILE: &str = "AGENTS.md";
/// The most of one file that is told.
const CHARS: usize = 20_000;
/// The most files told at once.
const AT_ONCE: usize = 4;

/// The rules of `folder` (relative to `root`, empty for the root itself).
fn read(root: &Path, ignore: &Ignore, folder: &str) -> Option<String> {
    let relative = if folder.is_empty() {
        FILE.to_string()
    } else {
        format!("{folder}/{FILE}")
    };
    if kept_home(ignore, root, &relative) {
        return None;
    }
    let text = std::fs::read_to_string(root.join(&relative)).ok()?;
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let cut: String = text.chars().take(CHARS).collect();
    Some(format!(
        "<instructions path=\"{relative}\">\n{cut}\n</instructions>"
    ))
}

/// The rules of the whole project, as they are told.
pub fn of_project(root: &Path, ignore: &Ignore) -> Option<String> {
    read(root, ignore, "")
}

/// The folders whose rules a run was told.
#[derive(Debug, Default)]
pub struct Told {
    looked: HashSet<String>,
    waiting: Vec<Block>,
}

impl Told {
    /// Looks for rules in the folders `files` (relative to `root`) are in.
    pub fn touch<'a>(
        &mut self,
        root: &Path,
        ignore: &Ignore,
        files: impl IntoIterator<Item = &'a str>,
    ) {
        for file in files {
            let folders: Vec<&str> = file.match_indices('/').map(|(at, _)| &file[..at]).collect();
            for folder in folders {
                if self.waiting.len() >= AT_ONCE {
                    return;
                }
                if self.looked.insert(folder.to_string())
                    && let Some(text) = read(root, ignore, folder)
                {
                    self.waiting.push(Block::text(text));
                }
            }
        }
    }

    /// The rules found since the last time.
    pub fn take(&mut self) -> Vec<Block> {
        std::mem::take(&mut self.waiting)
    }
}

#[cfg(test)]
#[path = "ai_rules_test.rs"]
mod tests;
