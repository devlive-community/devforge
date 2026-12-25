//! What a project tells agents about working in it: the text of its `AGENTS.md`, and of those in
//! folders below for the files under them. The agent's own folder ([`crate::ai_folder`]) may hold
//! one too, and where that is `.claude`, `CLAUDE.md` counts like `AGENTS.md`.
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
const CLAUDE: &str = "CLAUDE.md";
/// The most of one file that is told.
const CHARS: usize = 20_000;
/// The most files told at once.
const AT_ONCE: usize = 4;

/// The names rules have where the agent's folders are `folders`.
fn names(folders: &[String]) -> Vec<&'static str> {
    let claude = folders.iter().any(|folder| folder == ".claude");
    let mut names = vec![FILE];
    names.extend(claude.then_some(CLAUDE));
    names
}

/// The rules in the file at `relative`, as they are told.
fn read(root: &Path, ignore: &Ignore, relative: &str) -> Option<String> {
    if kept_home(ignore, root, relative) {
        return None;
    }
    let text = std::fs::read_to_string(root.join(relative)).ok()?;
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let cut: String = text.chars().take(CHARS).collect();
    Some(format!(
        "<instructions path=\"{relative}\">\n{cut}\n</instructions>"
    ))
}

/// The rules of the whole project, as they are told, and the files they are from.
pub fn of_project(
    root: &Path,
    ignore: &Ignore,
    folders: &[String],
) -> (Option<String>, Vec<String>) {
    let names = names(folders);
    let own = folders
        .iter()
        .flat_map(|folder| names.iter().map(move |name| format!("{folder}/{name}")));
    let files = names.iter().map(|name| (*name).to_string()).chain(own);
    let (mut texts, mut told) = (Vec::new(), Vec::new());
    for file in files {
        if let Some(text) = read(root, ignore, &file) {
            texts.push(text);
            told.push(file);
        }
    }
    ((!texts.is_empty()).then(|| texts.join("\n")), told)
}

/// The folders whose rules a run was told.
#[derive(Debug, Default)]
pub struct Told {
    names: Vec<&'static str>,
    looked: HashSet<String>,
    waiting: Vec<Block>,
}

impl Told {
    /// Nothing told yet, where the agent's folders are `folders`.
    pub fn new(folders: &[String]) -> Self {
        Self {
            names: names(folders),
            ..Self::default()
        }
    }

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
                if !self.looked.insert(folder.to_string()) {
                    continue;
                }
                for name in &self.names {
                    if let Some(text) = read(root, ignore, &format!("{folder}/{name}")) {
                        self.waiting.push(Block::text(text));
                    }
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
