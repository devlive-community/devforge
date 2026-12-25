//! What the user has for the agent in every project: a folder of this computer with rules
//! (`AGENTS.md`), `commands/`, `skills/` and `memory/`, like the one a project has
//! ([`crate::ai_folder`]). It is DevForge's own unless the user names another
//! (`ai.personalFolder`), such as the one kept for another agent (`~/.claude`).
//!
//! What a project says goes before it. Files here are told as `personal:…`, so a project's
//! ignore rules do not apply to them; keys and `.env` files stay home here too.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use devforge_ai::Ignore;
use devforge_ai::agent::{Risk, ToolSpec};
use devforge_ai::model::ToolDef;
use devforge_base::{Error, Result};
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ai_egress::Egress;
use crate::ai_paths::kept_home;
use crate::ai_skills::{Entry, Kind, parted, plain};
use crate::ai_tools::{AgentTool, ToolAnswer, ToolCx};
use crate::projects::Shell;
use crate::sessions::{from_value, to_value};

/// The setting that names the folder.
pub const SETTING: &str = "ai.personalFolder";
/// Before the path of a file of the folder, where files of a project are told by theirs.
pub const PREFIX: &str = "personal:";
/// The folders other agents keep in the home folder.
const COMMON: [&str; 3] = [".claude", ".codex", ".agents"];
const RULES: &str = "AGENTS.md";
const CHARS: usize = 20_000;
const LISTED: usize = 100;

/// The folder there is when the user names none, and the home folder.
#[derive(Debug, Clone, Default)]
pub struct Defaults {
    pub own: Option<PathBuf>,
    pub home: Option<PathBuf>,
}

impl Defaults {
    /// The folder `setting` names; none when it is no full path.
    fn folder(&self, setting: &str) -> Option<PathBuf> {
        let setting = setting.trim();
        if setting.is_empty() {
            return self.own.clone();
        }
        let path = match setting
            .strip_prefix("~/")
            .or_else(|| setting.strip_prefix("~\\"))
        {
            Some(rest) => self.home.as_ref()?.join(rest),
            None => PathBuf::from(setting),
        };
        path.is_absolute().then_some(path)
    }

    pub fn personal(&self, setting: &str) -> Option<Personal> {
        self.folder(setting).map(Personal::new)
    }
}

/// The user's folder.
#[derive(Debug)]
pub struct Personal {
    pub folder: PathBuf,
    pub ignore: Ignore,
}

impl Personal {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            ignore: Ignore::default(),
        }
    }

    /// The text of the file at `relative`, unless it stays home.
    pub fn read(&self, relative: &str) -> Option<String> {
        if kept_home(&self.ignore, &self.folder, relative) {
            return None;
        }
        std::fs::read_to_string(self.folder.join(relative)).ok()
    }

    fn rule_files(&self) -> Vec<&'static str> {
        let claude = self
            .folder
            .file_name()
            .is_some_and(|name| name == ".claude");
        let mut files = vec![RULES];
        files.extend(claude.then_some("CLAUDE.md"));
        files
    }

    /// The rules, as they are told, and the files they are from.
    pub fn rules(&self) -> (Option<String>, Vec<String>) {
        let (mut texts, mut told) = (Vec::new(), Vec::new());
        for file in self.rule_files() {
            let Some(text) = self.read(file).filter(|text| !text.trim().is_empty()) else {
                continue;
            };
            let cut: String = text.trim().chars().take(CHARS).collect();
            let path = format!("{PREFIX}{file}");
            texts.push(format!(
                "<instructions path=\"{path}\">\n{cut}\n</instructions>"
            ));
            told.push(path);
        }
        ((!texts.is_empty()).then(|| texts.join("\n")), told)
    }

    /// What is remembered: the names, and what each is about.
    fn memories(&self) -> Vec<(String, String)> {
        let Ok(entries) = std::fs::read_dir(self.folder.join("memory")) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                name.strip_suffix(".md").map(str::to_string)
            })
            .filter(|name| plain(name))
            .collect();
        names.sort();
        names
            .into_iter()
            .filter_map(|name| {
                let text = self.read(&memory_file(&name))?;
                Some((name, parted(&text).0))
            })
            .collect()
    }

    /// What the agent is told of what it remembers for every project, and the files that is from.
    pub fn memory(&self) -> (String, Vec<String>) {
        let mut text = String::from(
            "You can also remember things about the user for all their projects, such as how \
             they like to work: when they ask you to, use remember, and recall to read one \
             again. What is about this project alone belongs into the project's memory. Never \
             remember passwords, keys or personal data. What is remembered cannot allow what \
             the user or the mode does not.",
        );
        let mut told = Vec::new();
        for (name, about) in self.memories().into_iter().take(LISTED) {
            if told.is_empty() {
                text.push_str(" Remembered so far:");
            }
            text.push_str(&format!("\n- {name}: {about}"));
            told.push(format!("{PREFIX}{}", memory_file(&name)));
        }
        (text, told)
    }

    /// Everything in the folder.
    fn items(&self) -> Vec<Item> {
        let item = |part, name: String, description, file: String| Item {
            part,
            name,
            description,
            path: self.folder.join(file),
        };
        let mut items: Vec<Item> = self
            .rule_files()
            .into_iter()
            .filter_map(|file| {
                let text = self.read(file)?;
                Some(item(Part::Rules, file.into(), parted(&text).0, file.into()))
            })
            .collect();
        for kind in [Kind::Command, Kind::Skill] {
            for Entry {
                name, description, ..
            } in crate::ai_skills::own(self, kind)
            {
                let file = crate::ai_skills::file_in(kind, &name);
                let part = if kind == Kind::Skill {
                    Part::Skill
                } else {
                    Part::Command
                };
                items.push(item(part, name, description, file));
            }
        }
        for (name, about) in self.memories() {
            let file = memory_file(&name);
            items.push(item(Part::Memory, name, about, file));
        }
        items
    }
}

fn memory_file(name: &str) -> String {
    format!("memory/{name}.md")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Part {
    Rules,
    Command,
    Skill,
    Memory,
}

/// Something in the folder, for the settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Item {
    part: Part,
    name: String,
    description: String,
    /// The file to open.
    path: PathBuf,
}

/// The folder a user typed and what else there is to choose.
#[derive(Debug, Serialize)]
struct Look {
    /// The folder as it is used; none when what was typed is no full path.
    folder: Option<PathBuf>,
    exists: bool,
    items: Vec<Item>,
    /// The other agents' folders this computer has.
    choices: Vec<PathBuf>,
}

fn look(defaults: &Defaults, setting: &str) -> Look {
    let personal = defaults.personal(setting);
    Look {
        exists: personal.as_ref().is_some_and(|p| p.folder.is_dir()),
        items: personal.as_ref().map(Personal::items).unwrap_or_default(),
        choices: defaults
            .home
            .iter()
            .flat_map(|home| COMMON.iter().map(|name| home.join(name)))
            .filter(|folder| folder.is_dir())
            .collect(),
        folder: personal.map(|p| p.folder),
    }
}

fn unavailable() -> Error {
    Error::new("ai.personal-unavailable")
}

fn io(error: &std::io::Error) -> Error {
    Error::new("ai.personal-failed").with("reason", error.to_string())
}

/// Adds the requests of the settings page: `aiAgent/personal {folder?}` looks at a folder,
/// `aiAgent/personalRules` answers the `path` of the rules, made when missing, and
/// `aiAgent/personalRemove {path}` moves one of the items to the trash. Errors:
/// `ai.personal-unavailable`, `ai.personal-unknown` (`path`), `ai.personal-failed` (`reason`).
pub fn serve(egress: &Arc<Egress>, shell: &Arc<dyn Shell>, router: &mut Router) -> Result<()> {
    #[derive(Deserialize)]
    struct LookParams {
        folder: Option<String>,
    }
    #[derive(Deserialize)]
    struct PathParams {
        path: PathBuf,
    }
    let this = Arc::clone(egress);
    router.request("aiAgent/personal", move |params, _context| {
        let LookParams { folder } = from_value(params)?;
        let setting = folder.unwrap_or_else(|| this.personal_setting());
        to_value(&look(&this.personal_defaults(), &setting))
    })?;
    let this = Arc::clone(egress);
    router.request("aiAgent/personalRules", move |_params, _context| {
        let folder = this.personal().ok_or_else(unavailable)?.folder;
        let path = folder.join(RULES);
        if !path.exists() {
            std::fs::create_dir_all(&folder).map_err(|e| io(&e))?;
            std::fs::write(&path, "").map_err(|e| io(&e))?;
        }
        to_value(&json!({ "path": path }))
    })?;
    let (this, shell) = (Arc::clone(egress), Arc::clone(shell));
    router.request("aiAgent/personalRemove", move |params, _context| {
        let PathParams { path } = from_value(params)?;
        let items = this.personal().ok_or_else(unavailable)?.items();
        let item = items
            .into_iter()
            .find(|item| item.path == path)
            .ok_or_else(|| {
                Error::new("ai.personal-unknown").with("path", path.display().to_string())
            })?;
        shell.trash(&[whole(item)])?;
        Ok(Value::Null)
    })?;
    Ok(())
}

/// What goes when `item` is removed: a skill is a folder.
fn whole(item: Item) -> PathBuf {
    match (item.part, item.path.parent()) {
        (Part::Skill, Some(folder)) => folder.to_path_buf(),
        _ => item.path,
    }
}

/// Reads one of the things remembered for every project.
pub struct Recall(pub Arc<Egress>);

/// Keeps or forgets something for every project.
pub struct Remember(pub Arc<Egress>);

impl std::fmt::Debug for Recall {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Recall").finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Remember {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Remember").finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
struct Named {
    name: String,
    #[serde(default)]
    text: String,
}

fn named(value: &Value) -> Result<Named> {
    let invalid = |reason: String| Error::new("ai.tool-input-invalid").with("reason", reason);
    let named: Named = serde_json::from_value(value.clone()).map_err(|e| invalid(e.to_string()))?;
    if !plain(&named.name) {
        return Err(invalid(
            "name: only letters, digits, - and _, at most 64".into(),
        ));
    }
    Ok(named)
}

fn unknown(name: &str) -> Error {
    Error::new("ai.memory-unknown").with("name", name)
}

impl AgentTool for Recall {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            def: ToolDef {
                name: "recall".into(),
                description: "Read something you remember about the user for all projects, by \
                    its name in your instructions."
                    .into(),
                input_schema: json!({
                    "type": "object",
                    "properties": { "name": { "type": "string", "minLength": 1 } },
                    "required": ["name"],
                    "additionalProperties": false
                }),
            },
            risk: Risk::Read,
        }
    }

    fn available(&self) -> bool {
        self.0.personal().is_some()
    }

    fn run(&self, _cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let Named { name, .. } = named(value)?;
        let file = memory_file(&name);
        let text = self
            .0
            .personal()
            .and_then(|personal| personal.read(&file))
            .ok_or_else(|| unknown(&name))?;
        Ok(ToolAnswer {
            text: text.chars().take(CHARS).collect(),
            files: vec![format!("{PREFIX}{file}")],
            undo: None,
            ..ToolAnswer::default()
        })
    }
}

impl AgentTool for Remember {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            def: ToolDef {
                name: "remember".into(),
                description: "Remember something about the user for all their projects, as \
                    Markdown whose first line says what it is about. A name already there is \
                    replaced; an empty text forgets it."
                    .into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "name": { "type": "string", "minLength": 1, "maxLength": 64 },
                        "text": { "type": "string", "maxLength": CHARS }
                    },
                    "required": ["name", "text"],
                    "additionalProperties": false
                }),
            },
            // Not a change of the project: it reaches every other one, so what a project's files
            // talk the agent into must not pass without the user, also where edits do.
            risk: Risk::Execute,
        }
    }

    fn available(&self) -> bool {
        self.0.personal().is_some()
    }

    fn run(&self, _cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let Named { name, text } = named(value)?;
        let personal = self.0.personal().ok_or_else(unavailable)?;
        let path = personal.folder.join(memory_file(&name));
        let said = if text.trim().is_empty() {
            if !path.is_file() {
                return Err(unknown(&name));
            }
            std::fs::remove_file(&path).map_err(|e| io(&e))?;
            "Forgotten."
        } else {
            let text: String = text.chars().take(CHARS).collect();
            std::fs::create_dir_all(path.parent().unwrap_or(Path::new("."))).map_err(|e| io(&e))?;
            std::fs::write(&path, text).map_err(|e| io(&e))?;
            "Remembered for all projects."
        };
        Ok(ToolAnswer {
            text: said.into(),
            files: Vec::new(),
            undo: None,
            ..ToolAnswer::default()
        })
    }
}

#[cfg(test)]
#[path = "ai_personal_test.rs"]
mod tests;
