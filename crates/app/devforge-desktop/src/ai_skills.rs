//! What a project keeps for the agent to use again: skills it reads when a task needs them, and
//! commands the user calls by name.
//!
//! - `.devforge/skills/<name>/SKILL.md`: a skill. Its `description` goes with every task, the
//!   text only once the agent asks for it (`use_skill`) or the user types `/<name>`. Files next
//!   to it are read with the agent's own tools.
//! - `.devforge/commands/<name>.md`: a command. `/<name> words` stands for its text, with
//!   `$ARGUMENTS` for the words (they follow the text when it does not name them).
//!
//! Both may begin with `---` lines holding `description: …`. Files the project keeps home are
//! not read, and neither allows the agent anything it may not do otherwise.

use std::path::Path;

use devforge_ai::agent::{Risk, ToolSpec};
use devforge_ai::model::ToolDef;
use devforge_ai::{Ignore, estimate_tokens};
use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ai_paths::kept_home;
use crate::ai_tools::{AgentTool, ToolAnswer, ToolCx};

const SKILLS: &str = ".devforge/skills";
const COMMANDS: &str = ".devforge/commands";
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
    /// A command every project has. Its description is the page's, in the user's language.
    Builtin,
}

/// The commands every project has; one of the project's own of that name goes before it.
const BUILTIN: [(&str, &str); 5] = [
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
fn plain(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= 64
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
}

fn file_of(kind: Kind, name: &str) -> String {
    match kind {
        Kind::Skill => format!("{SKILLS}/{name}/SKILL.md"),
        Kind::Command => format!("{COMMANDS}/{name}.md"),
        Kind::Builtin => format!("/{name}"),
    }
}

/// The description and the text of a file, without what stands between its `---` lines.
fn parted(text: &str) -> (String, &str) {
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

fn read(root: &Path, ignore: &Ignore, kind: Kind, name: &str) -> Option<String> {
    if kind == Kind::Builtin {
        let own = BUILTIN.iter().find(|(own, _)| *own == name);
        return own.map(|(_, text)| (*text).to_string());
    }
    let relative = file_of(kind, name);
    if !plain(name) || kept_home(ignore, root, &relative) {
        return None;
    }
    let text = std::fs::read_to_string(root.join(relative)).ok()?;
    Some(text.chars().take(CHARS).collect())
}

fn of_kind(root: &Path, ignore: &Ignore, kind: Kind) -> Vec<Entry> {
    let folder = match kind {
        Kind::Skill => SKILLS,
        Kind::Command => COMMANDS,
        Kind::Builtin => return Vec::new(),
    };
    let Ok(entries) = std::fs::read_dir(root.join(folder)) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            match kind {
                Kind::Command => name.strip_suffix(".md").map(str::to_string),
                Kind::Skill | Kind::Builtin => Some(name),
            }
        })
        .collect();
    names.sort();
    names
        .into_iter()
        .take(MOST)
        .filter_map(|name| {
            let text = read(root, ignore, kind, &name)?;
            let description = parted(&text).0;
            Some(Entry {
                name,
                description,
                kind,
            })
        })
        .collect()
}

/// What can be called with a slash in the project at `root`; a command wins over a skill of
/// its name.
pub fn all(root: &Path, ignore: &Ignore) -> Vec<Entry> {
    let mut found = of_kind(root, ignore, Kind::Command);
    for skill in of_kind(root, ignore, Kind::Skill) {
        if found.iter().all(|entry| entry.name != skill.name) {
            found.push(skill);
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

/// The skills of the project, as they are told with every task.
pub fn listed(root: &Path, ignore: &Ignore) -> Option<String> {
    let mut text = String::new();
    for skill in of_kind(root, ignore, Kind::Skill) {
        let line = format!("\n- {}: {}", skill.name, skill.description);
        if estimate_tokens(&text) + estimate_tokens(&line) > LIST_TOKENS {
            break;
        }
        text.push_str(&line);
    }
    (!text.is_empty()).then_some(text)
}

fn told(kind: Kind, name: &str, body: &str) -> String {
    let path = file_of(kind, name);
    format!("<instructions path=\"{path}\">\n{body}\n</instructions>")
}

/// What `text` stands for when it calls a command or skill (`/name words`): the file and what
/// to tell the model along with the words themselves.
pub fn called(root: &Path, ignore: &Ignore, text: &str) -> Option<(String, String)> {
    let call = text.trim().strip_prefix('/')?;
    let (name, words) = call
        .split_once(char::is_whitespace)
        .map_or((call, ""), |(name, words)| (name, words.trim()));
    let with_words = |kind| Some((kind, read(root, ignore, kind, name)?));
    let command = with_words(Kind::Command).or_else(|| {
        // A skill of the project goes before what every project has.
        let skill = read(root, ignore, Kind::Skill, name);
        skill.is_none().then(|| with_words(Kind::Builtin))?
    });
    if let Some((kind, command)) = command {
        let body = parted(&command).1;
        let body = if body.contains("$ARGUMENTS") {
            body.replace("$ARGUMENTS", words)
        } else if words.is_empty() {
            body.to_string()
        } else {
            format!("{body}\n\n{words}")
        };
        return Some((file_of(kind, name), told(kind, name, &body)));
    }
    let skill = read(root, ignore, Kind::Skill, name)?;
    Some((
        file_of(Kind::Skill, name),
        told(Kind::Skill, name, parted(&skill).1),
    ))
}

/// Gives the agent the text of a skill.
pub struct UseSkill;

#[derive(Deserialize)]
struct Input {
    name: String,
}

impl AgentTool for UseSkill {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            def: ToolDef {
                name: "use_skill".into(),
                description: "Read one of the project's skills, listed by name in your \
                    instructions, before a task it is about. Files it names lie in its folder, \
                    .devforge/skills/<name>."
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

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let Input { name } = serde_json::from_value(value.clone())
            .map_err(|e| Error::new("ai.tool-input-invalid").with("reason", e.to_string()))?;
        let text = read(cx.root, cx.ignore, Kind::Skill, &name)
            .ok_or_else(|| Error::new("ai.skill-unknown").with("name", name.as_str()))?;
        Ok(ToolAnswer {
            text: told(Kind::Skill, &name, parted(&text).1),
            files: vec![file_of(Kind::Skill, &name)],
            undo: None,
        })
    }
}

#[cfg(test)]
#[path = "ai_skills_test.rs"]
mod tests;
