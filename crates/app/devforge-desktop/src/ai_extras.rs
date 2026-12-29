//! What the agent is given besides its tools, for the settings: the rules, commands, skills,
//! agents and memory of the open project ([`crate::ai_folder`]) and of the user
//! ([`crate::ai_personal`]). They are listed as the agent finds them, made, taken over from
//! elsewhere and removed here; they are changed in the editor.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use devforge_ai::Ignore;
use devforge_base::{Error, Result};
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ai_egress::Egress;
use crate::ai_paths::kept_home;
use crate::ai_skills::{Entry, Kind, file_in, files, parted, plain};
use crate::projects::Shell;
use crate::sessions::{from_value, to_value};

/// The most a skill taken over may hold.
const FILES: usize = 500;
const BYTES: u64 = 20 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Part {
    Rules,
    Command,
    Skill,
    Agent,
    Memory,
}

impl Part {
    /// The kind of what can be made here.
    fn kind(self) -> Option<Kind> {
        match self {
            Part::Command => Some(Kind::Command),
            Part::Skill => Some(Kind::Skill),
            Part::Agent => Some(Kind::Agent),
            Part::Rules | Part::Memory => None,
        }
    }
}

/// One of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Item {
    pub part: Part,
    pub name: String,
    pub description: String,
    /// The file to open.
    pub path: PathBuf,
}

/// The commands, skills and agents among `entries`, whose files lie below `root`.
pub fn items_of(root: &Path, entries: Vec<(Entry, String)>) -> Vec<Item> {
    let part = |kind| match kind {
        Kind::Skill => Part::Skill,
        Kind::Agent => Part::Agent,
        Kind::Command | Kind::Builtin => Part::Command,
    };
    entries
        .into_iter()
        .map(|(entry, file)| Item {
            part: part(entry.kind),
            name: entry.name,
            description: entry.description,
            path: root.join(file),
        })
        .collect()
}

/// What the project at `root` has in `folders`, and its rules.
fn of_project(root: &Path, ignore: &Ignore, folders: &[String]) -> Vec<Item> {
    let read = |file: &str| {
        (!kept_home(ignore, root, file))
            .then(|| std::fs::read_to_string(root.join(file)).ok())
            .flatten()
    };
    let mut rules = vec!["AGENTS.md"];
    rules.extend((folders[0] == ".claude").then_some("CLAUDE.md"));
    let mut items: Vec<Item> = rules
        .into_iter()
        .filter_map(|file| {
            Some(Item {
                part: Part::Rules,
                name: file.into(),
                description: parted(&read(file)?).0,
                path: root.join(file),
            })
        })
        .collect();
    for kind in [Kind::Command, Kind::Skill, Kind::Agent] {
        items.extend(items_of(root, files(root, ignore, folders, kind)));
    }
    let memory = format!("{}/memory", folders[0]);
    let mut names: Vec<String> = std::fs::read_dir(root.join(&memory))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".md"))
        .collect();
    names.sort();
    items.extend(names.into_iter().filter_map(|name| {
        let file = format!("{memory}/{name}");
        Some(Item {
            part: Part::Memory,
            description: parted(&read(&file)?).0,
            path: root.join(file),
            name: name.trim_end_matches(".md").into(),
        })
    }));
    items
}

/// A folder of another agent's in the project that is not looked at, and what it has.
#[derive(Debug, PartialEq, Eq, Serialize)]
struct Elsewhere {
    folder: String,
    count: usize,
}

fn elsewhere(root: &Path, ignore: &Ignore, folders: &[String]) -> Vec<Elsewhere> {
    crate::ai_folder::COMMON
        .iter()
        .filter(|folder| !folders.iter().any(|used| used == *folder))
        .map(|folder| {
            let only = [(*folder).to_string()];
            let kinds = [Kind::Command, Kind::Skill, Kind::Agent];
            let count = kinds
                .into_iter()
                .map(|kind| files(root, ignore, &only, kind).len())
                .sum();
            Elsewhere {
                folder: (*folder).into(),
                count,
            }
        })
        .filter(|found| found.count > 0)
        .collect()
}

fn failed(error: &std::io::Error) -> Error {
    Error::new("ai.extra-failed").with("reason", error.to_string())
}

/// The file a new `part` called `name` gets in `folder`. Errors: `ai.extra-name` (`name`),
/// `ai.extra-exists` (`name`).
fn place(folder: &Path, part: Part, name: &str) -> Result<PathBuf> {
    let kind = part.kind().filter(|_| plain(name));
    let kind = kind.ok_or_else(|| Error::new("ai.extra-name").with("name", name))?;
    let file = folder.join(file_in(kind, name));
    let taken = match (part, file.parent()) {
        (Part::Skill, Some(own)) => own.exists(),
        _ => file.exists(),
    };
    if taken {
        return Err(Error::new("ai.extra-exists").with("name", name));
    }
    Ok(file)
}

/// Makes a file with `text` below the lines that say what it is for.
fn make(folder: &Path, part: Part, name: &str, description: &str, text: &str) -> Result<PathBuf> {
    let file = place(folder, part, name)?;
    let description = description.split_whitespace().collect::<Vec<_>>().join(" ");
    let head = match part {
        Part::Command => String::new(),
        _ => format!("name: {name}\n"),
    };
    let text = format!("---\n{head}description: {description}\n---\n\n{text}\n");
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder).map_err(|e| failed(&e))?;
    }
    std::fs::write(&file, text).map_err(|e| failed(&e))?;
    Ok(file)
}

/// The files below `from`, relative to it; links are left out.
fn listed(from: &Path) -> Result<Vec<PathBuf>> {
    let large = || Error::new("ai.extra-large").with("path", from.display().to_string());
    let (mut found, mut bytes) = (Vec::new(), 0);
    let mut folders = vec![PathBuf::new()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(from.join(&folder)).map_err(|e| failed(&e))? {
            let entry = entry.map_err(|e| failed(&e))?;
            let (kind, path) = (
                entry.file_type().map_err(|e| failed(&e))?,
                folder.join(entry.file_name()),
            );
            if kind.is_dir() && entry.file_name() != ".git" {
                folders.push(path);
            } else if kind.is_file() {
                bytes += entry.metadata().map_err(|e| failed(&e))?.len();
                found.push(path);
            }
            if found.len() > FILES || folders.len() > FILES || bytes > BYTES {
                return Err(large());
            }
        }
    }
    Ok(found)
}

/// Copies the skill in the folder `from`. Errors: `ai.extra-no-skill` (`path`),
/// `ai.extra-large` (`path`), and those of [`place`].
fn take_over(folder: &Path, from: &Path) -> Result<PathBuf> {
    if !from.join("SKILL.md").is_file() {
        return Err(Error::new("ai.extra-no-skill").with("path", from.display().to_string()));
    }
    let name = from
        .file_name()
        .map(|name| name.to_string_lossy().trim().replace([' ', '.'], "-"))
        .unwrap_or_default();
    let file = place(folder, Part::Skill, &name)?;
    let target = file.parent().unwrap_or(folder);
    for path in listed(from)? {
        let to = target.join(&path);
        if let Some(folder) = to.parent() {
            std::fs::create_dir_all(folder).map_err(|e| failed(&e))?;
        }
        std::fs::copy(from.join(&path), to).map_err(|e| failed(&e))?;
    }
    Ok(file)
}

/// What goes when `item` is removed: a skill is a folder.
pub fn whole(item: Item) -> PathBuf {
    match (item.part, item.path.parent()) {
        (Part::Skill, Some(folder)) => folder.to_path_buf(),
        _ => item.path,
    }
}

/// Whose: a project's, or the user's for every project.
#[derive(Deserialize)]
struct Whose {
    workspace: Option<PathBuf>,
}

impl Whose {
    /// The folder new ones go to.
    fn folder(&self, egress: &Egress) -> Result<PathBuf> {
        match &self.workspace {
            Some(root) => Ok(root.join(&egress.agent_folders()[0])),
            None => egress
                .personal()
                .map(|personal| personal.folder)
                .ok_or_else(|| Error::new("ai.personal-unavailable")),
        }
    }

    fn items(&self, egress: &Egress) -> Vec<Item> {
        match &self.workspace {
            Some(root) => of_project(root, &egress.agent_ignore(root), &egress.agent_folders()),
            None => egress.personal().map(|p| p.items()).unwrap_or_default(),
        }
    }
}

/// Adds the requests of the settings page; without a `workspace` they are about the user's own.
/// `aiAgent/extras {workspace?}` lists them, `aiAgent/extraMake {part, name, description,
/// text}` and `aiAgent/extraTake {path}` answer the `path` of the new one's file, and
/// `aiAgent/extraRemove {path}` moves one to the trash. Errors: `ai.extra-unknown` (`path`),
/// `ai.extra-failed` (`reason`), `ai.personal-unavailable` and those of [`make`] and
/// [`take_over`].
pub fn serve(egress: &Arc<Egress>, shell: &Arc<dyn Shell>, router: &mut Router) -> Result<()> {
    #[derive(Deserialize)]
    struct MakeParams {
        #[serde(flatten)]
        whose: Whose,
        part: Part,
        name: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        text: String,
    }
    #[derive(Deserialize)]
    struct PathParams {
        #[serde(flatten)]
        whose: Whose,
        path: PathBuf,
    }
    let this = Arc::clone(egress);
    router.request("aiAgent/extras", move |params, _context| {
        let whose: Whose = from_value(params)?;
        let others = whose.workspace.as_ref().map(|root| {
            let ignore = this.agent_ignore(root);
            elsewhere(root, &ignore, &this.agent_folders())
        });
        to_value(&json!({
            "folder": whose.folder(&this).ok(),
            "items": whose.items(&this),
            "elsewhere": others.unwrap_or_default(),
        }))
    })?;
    let this = Arc::clone(egress);
    router.request("aiAgent/extraMake", move |params, _context| {
        let new: MakeParams = from_value(params)?;
        let folder = new.whose.folder(&this)?;
        let path = make(
            &folder,
            new.part,
            new.name.trim(),
            &new.description,
            &new.text,
        )?;
        to_value(&json!({ "path": path }))
    })?;
    let this = Arc::clone(egress);
    router.request("aiAgent/extraTake", move |params, _context| {
        let PathParams { whose, path } = from_value(params)?;
        let path = take_over(&whose.folder(&this)?, &path)?;
        to_value(&json!({ "path": path }))
    })?;
    let (this, shell) = (Arc::clone(egress), Arc::clone(shell));
    router.request("aiAgent/extraRemove", move |params, _context| {
        let PathParams { whose, path } = from_value(params)?;
        let found = whose
            .items(&this)
            .into_iter()
            .find(|item| item.path == path);
        let item = found.ok_or_else(|| {
            Error::new("ai.extra-unknown").with("path", path.display().to_string())
        })?;
        shell.trash(&[whole(item)])?;
        Ok(Value::Null)
    })?;
    Ok(())
}

#[cfg(test)]
#[path = "ai_extras_test.rs"]
mod tests;
