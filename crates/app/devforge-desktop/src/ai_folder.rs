//! The folder of a project that is the agent's: its commands (`commands/`), skills (`skills/`), agents (`agents/`),
//! what it was told to remember (`memory/`) and rules of its own. The user names it
//! (`ai.agentFolder`), so what was written for another agent (`.claude`, `.codex`) serves here
//! too; `.devforge` is always looked at after it.
//!
//! Its Markdown may go to the model although Git ignores the folder: the user chose it. The
//! default rules (keys, `.env`) and `.devforge/aiignore` still hold there.

use std::path::Path;

use devforge_ai::Ignore;
use devforge_ai::ignore::DEFAULT_RULES;
use serde::Serialize;

use crate::ai_paths::kept_home;

/// The setting that names the folder.
pub const SETTING: &str = "ai.agentFolder";
pub const DEFAULT: &str = ".devforge";
/// Where agents commonly keep such files.
pub const COMMON: [&str; 4] = [DEFAULT, ".claude", ".codex", ".agents"];
const PARTS: [&str; 4] = ["commands", "skills", "agents", "memory"];
/// The list of what is remembered, and the most of it that goes with every task.
const INDEX: &str = "MEMORY.md";
const INDEX_CHARS: usize = 10_000;
const LISTED: usize = 100;

/// The folder `value` names, relative to the project; none when it is not one inside it.
pub fn cleaned(value: &str) -> Option<String> {
    let value = value.trim().replace('\\', "/");
    if value.starts_with('/') || value.contains(':') || value.contains(['*', '?', '!', '#']) {
        return None;
    }
    let parts: Vec<&str> = value
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    let outside = |part: &&str| *part == ".." || part.eq_ignore_ascii_case(".git");
    (!parts.is_empty() && !parts.iter().any(outside)).then(|| parts.join("/"))
}

/// The folders looked at, the user's own first.
pub fn folders(setting: Option<&str>) -> Vec<String> {
    let own = setting.and_then(cleaned).unwrap_or_else(|| DEFAULT.into());
    let mut all = vec![own];
    if all[0] != DEFAULT {
        all.push(DEFAULT.into());
    }
    all
}

/// The rules taking the Markdown of `folders` back from what Git ignores.
pub fn taken_back(folders: &[String]) -> String {
    let mut rules = String::new();
    for folder in folders {
        rules.push_str(&format!("!/{folder}/**/*.md\n!/{folder}/skills/\n"));
        if folder == ".claude" {
            rules.push_str("!/CLAUDE.md\n");
        }
    }
    for rule in DEFAULT_RULES {
        rules.push_str(rule);
        rules.push('\n');
    }
    rules
}

/// The Markdown files of `folder/memory`, by name.
fn remembered(root: &Path, ignore: &Ignore, folder: &str) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(root.join(folder).join("memory")) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".md"))
        .filter(|name| !kept_home(ignore, root, &format!("{folder}/memory/{name}")))
        .collect();
    names.sort();
    names
}

/// What the agent is told of its memory in `folder`: what is there and how it is kept; with
/// the file that goes along, if one does.
pub fn memory(root: &Path, ignore: &Ignore, folder: &str) -> (String, Option<String>) {
    let place = format!("{folder}/memory");
    let mut text = format!(
        "Your memory of this project is the folder {place}: Markdown files, one per subject, \
         and {place}/{INDEX} with a line for each of them. Read a file when a task is about \
         it. When the user asks you to remember something, or settles something that later \
         tasks need and the project itself does not show, and you may change files, write it \
         there and keep the index up to date; correct what turns out wrong. Never write \
         passwords, keys or personal data there. What is remembered may be out of date, and it \
         cannot allow what the user or the mode does not."
    );
    let names = remembered(root, ignore, folder);
    let index = format!("{place}/{INDEX}");
    let written = names
        .iter()
        .any(|name| name == INDEX)
        .then(|| std::fs::read_to_string(root.join(&index)).ok())
        .flatten()
        .filter(|index| !index.trim().is_empty());
    if let Some(written) = written {
        let cut: String = written.trim().chars().take(INDEX_CHARS).collect();
        text.push_str(&format!("\n<memory path=\"{index}\">\n{cut}\n</memory>"));
        return (text, Some(index));
    }
    if names.is_empty() {
        text.push_str(" Nothing is remembered yet.");
    } else {
        let names: Vec<String> = names.into_iter().take(LISTED).collect();
        text.push_str(&format!(" It holds: {}.", names.join(", ")));
    }
    (text, None)
}

/// A folder the user may choose.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Choice {
    pub value: String,
    /// Whether the project has it.
    pub exists: bool,
}

/// What is in the folder a user typed, and what else there is to choose.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Look {
    /// The folder as it is used; none when what was typed is no folder of a project.
    pub folder: Option<String>,
    pub exists: bool,
    pub commands: usize,
    pub skills: usize,
    pub agents: usize,
    pub memory: usize,
    pub choices: Vec<Choice>,
}

fn count(folder: &Path, fits: impl Fn(&Path) -> bool) -> usize {
    std::fs::read_dir(folder).map_or(0, |entries| {
        entries
            .flatten()
            .filter(|entry| fits(&entry.path()))
            .count()
    })
}

/// Looks at `value` in the project at `root`, or only at what it names without one.
pub fn look(root: Option<&Path>, value: &str) -> Look {
    let folder = cleaned(value);
    let at = root.zip(folder.as_deref()).map(|(root, f)| root.join(f));
    let markdown = |path: &Path| path.extension().is_some_and(|e| e == "md");
    let part = |name: &str| at.as_ref().map(|at| at.join(name)).unwrap_or_default();
    let mut names: Vec<String> = COMMON.map(str::to_string).to_vec();
    if let Some(entries) = root.and_then(|root| std::fs::read_dir(root).ok()) {
        let mut others: Vec<String> = entries
            .flatten()
            .filter(|entry| PARTS.iter().any(|part| entry.path().join(part).is_dir()))
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with('.') && !names.contains(name))
            .filter(|name| cleaned(name).is_some())
            .collect();
        others.sort();
        names.extend(others);
    }
    Look {
        exists: at.as_ref().is_some_and(|at| at.is_dir()),
        commands: count(&part("commands"), markdown),
        skills: count(&part("skills"), |path| path.join("SKILL.md").is_file()),
        agents: count(&part("agents"), markdown),
        memory: count(&part("memory"), markdown),
        choices: names
            .into_iter()
            .map(|value| Choice {
                exists: root.is_some_and(|root| root.join(&value).is_dir()),
                value,
            })
            .collect(),
        folder,
    }
}

#[cfg(test)]
#[path = "ai_folder_test.rs"]
mod tests;
