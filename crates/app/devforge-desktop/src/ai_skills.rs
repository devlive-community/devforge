//! What a project keeps for the agent to use again: skills it reads when a task needs them,
//! commands the user calls by name, and agents it has look into something.
//!
//! - `skills/<name>/SKILL.md`: a skill. Its `description` goes with every task, the
//!   text only once the agent asks for it (`use_skill`) or the user types `/<name>`. Files next
//!   to it are read with the agent's own tools.
//! - `commands/<name>.md`: a command; one in a folder is called `/<folder>:<name>`. `/<name> words` stands for its text, with
//!   `$ARGUMENTS` for the words (they follow the text when it does not name them).
//! - `agents/<name>.md`: an agent of its own for one kind of question ([`crate::ai_subagents`]).
//!   Its text is what it is told; `/<name> words` has it look into the words.
//!
//! They lie in the agent's folders ([`crate::ai_folder`]), the first of which wins, and in the
//! user's own folder ([`crate::ai_personal`]), which comes after them.
//! All may begin with `---` lines holding `description: …`. Files the project keeps home are
//! not read, and none allows the agent anything it may not do otherwise.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use devforge_ai::agent::{Risk, ToolSpec};
use devforge_ai::model::ToolDef;
use devforge_ai::{Ignore, estimate_tokens};
use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ai_egress::Egress;
use crate::ai_folder::markdown_in;
use crate::ai_paths::{Place, kept_home, place};
use crate::ai_personal::{PREFIX, Personal};
use crate::ai_tools::{AgentTool, ToolAnswer, ToolCx};

/// The user's setting: the files of the skills, commands and agents that are turned off.
pub const OFF: &str = "ai.extrasOff";

/// The most of one kind that is looked at, and the longest text of one.
const MOST: usize = 50;
const CHARS: usize = 30_000;
const DESCRIPTION_CHARS: usize = 300;
/// The most tokens the list of skills takes of every task.
const LIST_TOKENS: u64 = 3_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Skill,
    Command,
    Agent,
    /// A command every project has. Its description is the page's, in the user's language.
    Builtin,
}

/// The commands every project has; one of the project's own of that name goes before it.
const BUILTIN: [(&str, &str); 6] = [
    (
        "explain",
        "Explain what is named below, or the project as a whole when nothing is: what it is \
         for, how it works and what to know before changing it. Read the code first. Change \
         nothing.",
    ),
    (
        "fix",
        "Find the cause of the problem named below, or of the errors the project has now when \
         nothing is. Fix the cause, not the symptom, and check that it is gone.",
    ),
    (
        "init",
        "Look at how this project is built, tested and laid out, then write AGENTS.md at its \
         root for agents that will work on it: the commands to build, test and check it, how \
         the code is organised, and the conventions that its files show. Keep it short and \
         leave out what anyone would guess. If AGENTS.md is there already, improve it.",
    ),
    (
        "investigate",
        "Have what is named below looked into side by side, or the main parts of this project \
         when nothing is: split it into two to four questions that do not depend on each other, \
         give them all to investigate in one call, then put the answers together. Change \
         nothing.",
    ),
    (
        "review",
        "Review what is named below, or the changes not yet committed when nothing is. Report \
         real problems only, the worst first, each with its file and line, when it goes wrong \
         and how to fix it. Change nothing.",
    ),
    (
        "test",
        "Write tests for what is named below, or for the changes not yet committed when nothing \
         is, the way the project's other tests are written. Run them and make them pass \
         without hiding a fault they find.",
    ),
];

/// A skill or command by the name it is called with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub name: String,
    pub description: String,
    pub kind: Kind,
}

/// Whether `name` can be typed after a slash and is no path.
pub fn plain(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= 64
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
}

/// Whether `name` can name a file of its own: [`plain`], after the folders it is in, if any,
/// each followed by a colon (`git:commit` is `git/commit.md`).
pub fn nested(name: &str) -> bool {
    name.split(':').count() <= 5 && name.split(':').all(plain)
}

/// The names of the Markdown files under `folder`, as [`nested`] has them.
pub fn names_in(folder: &Path) -> Vec<String> {
    markdown_in(folder)
        .iter()
        .filter_map(|file| Some(file.strip_suffix(".md")?.replace('/', ":")))
        .filter(|name| nested(name))
        .collect()
}

/// The file of `name`, relative to the folder it is in.
pub fn file_in(kind: Kind, name: &str) -> String {
    let name = name.replace(':', "/");
    match kind {
        Kind::Skill => format!("skills/{name}/SKILL.md"),
        Kind::Command => format!("commands/{name}.md"),
        Kind::Agent => format!("agents/{name}.md"),
        Kind::Builtin => format!("/{name}"),
    }
}

/// The description and the text of a file, without what stands between its `---` lines.
pub fn parted(text: &str) -> (String, &str) {
    let text = text.trim_start_matches('\u{feff}');
    let mut description = String::new();
    let mut body = text;
    if let Some(rest) = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))
    {
        let mut at = 0;
        for line in rest.split_inclusive('\n') {
            at += line.len();
            if line.trim_end() == "---" {
                body = &rest[at..];
                break;
            }
            if let Some(value) = line.strip_prefix("description:") {
                description = value.trim().trim_matches(['"', '\'']).to_string();
            }
        }
        if body.len() == text.len() {
            // Never closed: a line, not a head.
            description.clear();
        }
    }
    if description.is_empty() {
        let first = body.lines().map(str::trim).find(|line| !line.is_empty());
        description = first
            .unwrap_or_default()
            .trim_start_matches('#')
            .trim()
            .into();
    }
    (
        description.chars().take(DESCRIPTION_CHARS).collect(),
        body.trim(),
    )
}

/// Where to look: `folders` of the project at `root`, then the user's own.
#[derive(Debug, Clone, Copy)]
pub struct Site<'a> {
    pub root: &'a Path,
    pub ignore: &'a Ignore,
    pub folders: &'a [String],
    pub personal: Option<&'a Personal>,
    /// The files the user turned off, which are passed over ([`OFF`]).
    pub off: &'a [PathBuf],
}

/// The file and the text of `name`, from the first folder of `site` that has it.
fn read(site: &Site<'_>, kind: Kind, name: &str) -> Option<(String, String)> {
    if kind == Kind::Builtin {
        let own = BUILTIN.iter().find(|(own, _)| *own == name);
        return own.map(|(_, text)| (file_in(kind, name), (*text).to_string()));
    }
    if !(plain(name) || kind != Kind::Skill && nested(name)) {
        return None;
    }
    let cut = |text: String| text.chars().take(CHARS).collect();
    let inside = file_in(kind, name);
    let of_project = site.folders.iter().find_map(|folder| {
        let file = format!("{folder}/{inside}");
        let path = site.root.join(&file);
        if kept_home(site.ignore, site.root, &file) || site.off.contains(&path) {
            return None;
        }
        let text = std::fs::read_to_string(path).ok()?;
        Some((file, cut(text)))
    });
    of_project.or_else(|| {
        let personal = site.personal?;
        if site.off.contains(&personal.folder.join(&inside)) {
            return None;
        }
        let text = personal.read(&inside)?;
        Some((format!("{PREFIX}{inside}"), cut(text)))
    })
}

/// What `folders` of `root` have of `kind`, each with its file.
pub fn files(root: &Path, ignore: &Ignore, folders: &[String], kind: Kind) -> Vec<(Entry, String)> {
    let site = Site {
        root,
        ignore,
        folders,
        personal: None,
        off: &[],
    };
    of_kind(&site, kind)
        .into_iter()
        .filter_map(|entry| {
            let (file, _) = read(&site, kind, &entry.name)?;
            Some((entry, file))
        })
        .collect()
}

/// What the user has of `kind` for every project, each with its file in their folder.
pub fn own(personal: &Personal, kind: Kind) -> Vec<(Entry, String)> {
    let site = Site {
        root: &personal.folder,
        ignore: &personal.ignore,
        folders: &[],
        personal: Some(personal),
        off: &[],
    };
    of_kind(&site, kind)
        .into_iter()
        .map(|entry| {
            let file = file_in(kind, &entry.name);
            (entry, file)
        })
        .collect()
}

fn of_kind(site: &Site<'_>, kind: Kind) -> Vec<Entry> {
    let part = match kind {
        Kind::Skill => "skills",
        Kind::Command => "commands",
        Kind::Agent => "agents",
        Kind::Builtin => return Vec::new(),
    };
    let names: BTreeSet<String> = site
        .folders
        .iter()
        .map(|folder| site.root.join(folder))
        .chain(site.personal.map(|personal| personal.folder.clone()))
        .flat_map(|folder| {
            let folder = folder.join(part);
            if kind != Kind::Skill {
                return names_in(&folder);
            }
            std::fs::read_dir(folder).map_or_else(
                |_| Vec::new(),
                |entries| {
                    entries
                        .flatten()
                        .map(|entry| entry.file_name().to_string_lossy().into_owned())
                        .collect()
                },
            )
        })
        .collect();
    names
        .into_iter()
        .take(MOST)
        .filter_map(|name| {
            let (_, text) = read(site, kind, &name)?;
            let description = parted(&text).0;
            Some(Entry {
                name,
                description,
                kind,
            })
        })
        .collect()
}

/// What can be called with a slash in `site`; a command wins over a skill of
/// its name, and that over an agent.
pub fn all(site: &Site<'_>) -> Vec<Entry> {
    let mut found = of_kind(site, Kind::Command);
    for kind in [Kind::Skill, Kind::Agent] {
        for other in of_kind(site, kind) {
            if found.iter().all(|entry| entry.name != other.name) {
                found.push(other);
            }
        }
    }
    for (name, _) in BUILTIN {
        if found.iter().all(|entry| entry.name != name) {
            found.push(Entry {
                name: name.into(),
                description: String::new(),
                kind: Kind::Builtin,
            });
        }
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

/// Where `file` lies, as [`read`] names it: in the project or in the user's own folder.
pub fn full_path(root: &Path, personal: Option<&Personal>, file: &str) -> PathBuf {
    match (file.strip_prefix(PREFIX), personal) {
        (Some(inside), Some(personal)) => personal.folder.join(inside),
        _ => root.join(file),
    }
}

/// The skills or agents there are, as they are told with every task; those whose file is among
/// `changing` as such.
pub fn listed(kind: Kind, site: &Site<'_>, changing: &[PathBuf]) -> Option<String> {
    let mut text = String::new();
    for skill in of_kind(site, kind) {
        let changes = !changing.is_empty()
            && read(site, kind, &skill.name).is_some_and(|(file, _)| {
                changing.contains(&full_path(site.root, site.personal, &file))
            });
        let may = if changes { " (may change files)" } else { "" };
        let line = format!("\n- {}{may}: {}", skill.name, skill.description);
        if estimate_tokens(&text) + estimate_tokens(&line) > LIST_TOKENS {
            break;
        }
        text.push_str(&line);
    }
    (!text.is_empty()).then_some(text)
}

/// The file of the agent `name` and what it is told.
pub fn agent(site: &Site<'_>, name: &str) -> Option<(String, String)> {
    let (file, text) = read(site, Kind::Agent, name)?;
    let text = parted(&text).1.to_string();
    Some((file, text))
}

fn told(path: &str, body: &str) -> String {
    format!("<instructions path=\"{path}\">\n{body}\n</instructions>")
}

/// What `text` stands for when it calls a command or skill (`/name words`): the file and what
/// to tell the model along with the words themselves.
pub fn called(site: &Site<'_>, text: &str) -> Option<(String, String)> {
    let call = text.trim().strip_prefix('/')?;
    let (name, words) = call
        .split_once(char::is_whitespace)
        .map_or((call, ""), |(name, words)| (name, words.trim()));
    let of = |kind| read(site, kind, name);
    let skill = of(Kind::Skill);
    let agent = of(Kind::Agent);
    let command = of(Kind::Command).or_else(|| {
        // What the project has goes before what every project has.
        (skill.is_none() && agent.is_none()).then(|| of(Kind::Builtin))?
    });
    if let Some((file, command)) = command {
        let body = parted(&command).1;
        let body = if body.contains("$ARGUMENTS") {
            body.replace("$ARGUMENTS", words)
        } else if words.is_empty() {
            body.to_string()
        } else {
            format!("{body}\n\n{words}")
        };
        let text = told(&file, &body);
        return Some((file, text));
    }
    if let Some((file, skill)) = skill {
        let text = told(&file, parted(&skill).1);
        return Some((file, text));
    }
    let (file, _) = agent?;
    let text = told(
        &file,
        &format!(
            "Have the agent \"{name}\" look into this with investigate, as several questions in \
             one call when its parts do not depend on each other, then tell what it found:\n\n\
             {words}"
        ),
    );
    Some((file, text))
}

/// Gives the agent the text of a skill.
pub struct UseSkill(pub Arc<Egress>);

impl std::fmt::Debug for UseSkill {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UseSkill").finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
struct Input {
    name: String,
    #[serde(default)]
    file: Option<String>,
}

/// The text of `file`, which lies beside the skill at `skill`.
fn beside(root: &Path, ignore: &Ignore, skill: &str, file: &str) -> Result<(String, String)> {
    let unknown = || Error::new("ai.tool-not-found").with("path", file);
    let folder = skill.strip_suffix("SKILL.md").ok_or_else(unknown)?;
    let relative = format!("{folder}{file}");
    let inside = root.join(folder);
    if !matches!(place(&inside, &inside.join(file)), Place::Inside(_))
        || kept_home(ignore, root, &relative)
    {
        return Err(unknown());
    }
    let text = std::fs::read_to_string(root.join(&relative)).map_err(|_| unknown())?;
    Ok((relative, text.chars().take(CHARS).collect()))
}

impl AgentTool for UseSkill {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            def: ToolDef {
                name: "use_skill".into(),
                description: "Read one of the skills listed by name in your \
                    instructions, before a task it is about. With file, read a file of the \
                    skill's folder that it names."
                    .into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "name": { "type": "string", "minLength": 1 },
                        "file": { "type": "string", "minLength": 1 }
                    },
                    "required": ["name"],
                    "additionalProperties": false
                }),
            },
            risk: Risk::Read,
        }
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let Input { name, file: wanted } = serde_json::from_value(value.clone())
            .map_err(|e| Error::new("ai.tool-input-invalid").with("reason", e.to_string()))?;
        let folders = self.0.agent_folders();
        let personal = self.0.personal();
        let mine = personal.as_ref();
        let site = Site {
            root: cx.root,
            ignore: cx.ignore,
            folders: &folders,
            personal: mine,
            off: &self.0.extras_off(),
        };
        let (file, text) = read(&site, Kind::Skill, &name)
            .ok_or_else(|| Error::new("ai.skill-unknown").with("name", name.as_str()))?;
        if let Some(wanted) = wanted {
            let (file, text) = match (file.strip_prefix(PREFIX), mine) {
                (Some(skill), Some(mine)) => {
                    let (file, text) = beside(&mine.folder, &mine.ignore, skill, &wanted)?;
                    (format!("{PREFIX}{file}"), text)
                }
                _ => beside(cx.root, cx.ignore, &file, &wanted)?,
            };
            return Ok(ToolAnswer {
                text: told(&file, &text),
                files: vec![file],
                undo: None,
                ..ToolAnswer::default()
            });
        }
        Ok(ToolAnswer {
            text: told(&file, parted(&text).1),
            files: vec![file],
            undo: None,
            ..ToolAnswer::default()
        })
    }
}

#[cfg(test)]
#[path = "ai_skills_test.rs"]
mod tests;
