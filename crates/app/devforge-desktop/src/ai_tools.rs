//! The tools the agent calls, each with its schema and risk. A tool works inside the workspace
//! only, never on what the AI ignore rules keep home, and answers with text for the model.
//!
//! Errors are codes the model reads back: `ai.tool-path-outside` (`path`), `ai.policy-blocked`
//! (`path`), `ai.tool-not-found` (`path`), `ai.tool-binary` (`path`), `ai.tool-io` (`path`,
//! `reason`), `ai.tool-input-invalid` (`reason`).

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use devforge_ai::{Ignore, Risk, ToolDef, ToolSpec};
use devforge_base::{CancellationToken, Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use devforge_vfs::{FileSystemProvider, VfsPath};

use crate::ai_paths::{Place, place};

/// The most lines `read_file` answers at once.
const READ_LINES: usize = 500;
/// The most entries `list_dir` answers.
const LIST_ENTRIES: usize = 300;
/// The deepest `list_dir` goes.
const LIST_DEPTH: u64 = 3;

/// Reads the text of a file open in an editor, if it is open.
pub type TextReader = dyn Fn(&Path) -> Option<String> + Send + Sync;

/// What a tool runs with.
pub struct ToolCx<'a> {
    pub root: &'a Path,
    pub ignore: &'a Ignore,
    pub token: &'a CancellationToken,
    /// The text of a file open in an editor, which may be newer than the disk's.
    pub open_text: &'a TextReader,
    /// Tells how the parts of a long call are getting on.
    pub tell: &'a dyn Fn(&[Progress]),
    /// How the commands it runs are confined.
    pub sandbox: devforge_ai::Confinement,
}

/// A part of a long call, as its card shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub title: String,
    pub state: ProgressState,
    /// The tool it used last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doing: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProgressState {
    Running,
    Done,
    Failed,
}

impl std::fmt::Debug for ToolCx<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToolCx")
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}

/// What a tool answered: text for the model, and the files whose content it carries.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolAnswer {
    pub text: String,
    /// Relative to the workspace, for the request log.
    pub files: Vec<String>,
    /// What there is to look at beside the text.
    pub pictures: Vec<devforge_ai::Picture>,
    /// What it changed, to take back: kept as a checkpoint of the session.
    pub undo: Option<devforge_refactor::Undo>,
}

/// A tool the agent may call.
pub trait AgentTool: Send + Sync {
    fn spec(&self) -> ToolSpec;
    /// Whether it can be offered as the IDE is set up.
    fn available(&self) -> bool {
        true
    }
    fn run(&self, cx: &ToolCx<'_>, input: &Value) -> Result<ToolAnswer>;
}

fn input<T: serde::de::DeserializeOwned>(value: &Value) -> Result<T> {
    serde_json::from_value(value.clone())
        .map_err(|e| Error::new("ai.tool-input-invalid").with("reason", e.to_string()))
}

/// `path` (relative to `root`, or absolute inside it) as a file of the workspace and its relative
/// form; a folder's is the one links lead to, so what is in it goes by its real name. Errors: `ai.tool-path-outside`, `ai.policy-blocked`.
pub fn resolve(cx: &ToolCx<'_>, path: &str) -> Result<(PathBuf, String)> {
    let outside = || Error::new("ai.tool-path-outside").with("path", path);
    let given = Path::new(path);
    let relative = if given.is_absolute() {
        given.strip_prefix(cx.root).map_err(|_| outside())?
    } else {
        given
    };
    let mut parts: Vec<String> = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(part) => parts.push(part.to_string_lossy().into_owned()),
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop().ok_or_else(outside)?;
            }
            Component::RootDir | Component::Prefix(_) => return Err(outside()),
        }
    }
    let blocked = |relative: &str| {
        !relative.is_empty()
            && (cx.ignore.ignores(relative) || relative.split('/').any(|part| part == ".git"))
    };
    let named = parts.join("/");
    if blocked(&named) {
        return Err(Error::new("ai.policy-blocked").with("path", named));
    }
    let absolute = parts
        .iter()
        .fold(cx.root.to_path_buf(), |p, part| p.join(part));
    let Place::Inside(real) = place(cx.root, &absolute) else {
        return Err(outside());
    };
    if blocked(&real) {
        return Err(Error::new("ai.policy-blocked").with("path", named));
    }
    let relative = if absolute.is_dir() { real } else { named };
    Ok((
        absolute,
        if relative.is_empty() {
            ".".into()
        } else {
            relative
        },
    ))
}

fn spec(name: &str, description: &str, risk: Risk, schema: Value) -> ToolSpec {
    ToolSpec {
        def: ToolDef {
            name: name.into(),
            description: description.into(),
            input_schema: schema,
        },
        risk,
    }
}

/// Reads a file, with line numbers.
#[derive(Debug, Default)]
pub struct ReadFile {
    /// Gives the text of documents.
    pub texts: Option<Arc<crate::file_texts::FileTexts>>,
    pub archives: devforge_vfs::ArchiveFileSystem,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadInput {
    path: String,
    #[serde(default)]
    start_line: Option<usize>,
    #[serde(default)]
    end_line: Option<usize>,
}

impl ReadFile {
    /// The name and the text of the file `entry` in `archive`, which may lead into another
    /// archive (`lib/b.jar!/a.txt`).
    fn in_archive(&self, cx: &ToolCx<'_>, archive: &str, entry: &str) -> Result<(String, String)> {
        let (file, relative) = resolve(cx, archive)?;
        let relative = format!("{relative}!/{entry}");
        // What is kept from the AI on disk is kept from it in an archive too.
        if entry.split("!/").any(|part| cx.ignore.ignores(part)) {
            return Err(Error::new("ai.policy-blocked").with("path", relative));
        }
        let local = VfsPath::from_local(&file)?;
        let path = VfsPath::parse(&format!("jar://{}!/{entry}", local.path()))?;
        let bytes = self.archives.read(&path)?;
        if bytes.iter().take(8000).any(|b| *b == 0) {
            return Err(Error::new("ai.tool-binary").with("path", relative));
        }
        Ok((relative, String::from_utf8_lossy(&bytes).into_owned()))
    }
}

impl AgentTool for ReadFile {
    fn spec(&self) -> ToolSpec {
        spec(
            "read_file",
            "Read a text file of the project, with line numbers. Paths are relative to the project \
             root. Long files come in parts: give startLine and endLine (1-based, inclusive) to \
             read another part. Documents an installed plugin can read are given as their text. \
             A file in a zip or jar is read as libs/a.jar!/its/path.",
            Risk::Read,
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "minLength": 1 },
                    "startLine": { "type": "integer", "minimum": 1 },
                    "endLine": { "type": "integer", "minimum": 1 }
                },
                "required": ["path"],
                "additionalProperties": false
            }),
        )
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let ReadInput {
            path,
            start_line,
            end_line,
        } = input(value)?;
        let packed = path
            .split_once("!/")
            .map(|(archive, entry)| self.in_archive(cx, archive, entry))
            .transpose()?;
        let (file, relative) = match &packed {
            Some((relative, _)) => (PathBuf::new(), relative.clone()),
            None => resolve(cx, &path)?,
        };
        let stopped = || cx.token.is_cancelled();
        let document = self.texts.as_ref().and_then(|t| t.of(&file, &stopped));
        let text = if let Some((_, text)) = packed {
            text
        } else if let Some(text) = document {
            text?.to_string()
        } else if let Some(text) = (cx.open_text)(&file) {
            text
        } else {
            if !file.is_file() {
                return Err(Error::new("ai.tool-not-found").with("path", relative));
            }
            let bytes = std::fs::read(&file).map_err(|e| {
                Error::new("ai.tool-io")
                    .with("path", relative.clone())
                    .with("reason", e.to_string())
            })?;
            if bytes.iter().take(8000).any(|b| *b == 0) {
                return Err(Error::new("ai.tool-binary").with("path", relative));
            }
            String::from_utf8_lossy(&bytes).into_owned()
        };
        let lines: Vec<&str> = text.lines().collect();
        let total = lines.len();
        let start = start_line.unwrap_or(1).max(1);
        let end = end_line
            .unwrap_or(usize::MAX)
            .min(total)
            .min(start.saturating_add(READ_LINES - 1));
        let mut out = String::new();
        if total == 0 {
            out.push_str("(empty file)\n");
        } else if start > total {
            out.push_str(&format!("(the file has {total} lines)\n"));
        } else {
            for (index, line) in lines[start - 1..end].iter().enumerate() {
                out.push_str(&format!("{:>5}| {line}\n", start + index));
            }
            if end < total || start > 1 {
                out.push_str(&format!("(lines {start}-{end} of {total})\n"));
            }
        }
        Ok(ToolAnswer {
            text: out,
            files: vec![if start > 1 || end < total {
                format!("{relative}:{start}-{end}")
            } else {
                relative
            }],
            undo: None,
            ..ToolAnswer::default()
        })
    }
}

/// Lists a folder.
pub struct ListDir;

#[derive(Deserialize)]
struct ListInput {
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    depth: Option<u64>,
}

fn list(cx: &ToolCx<'_>, dir: &Path, prefix: &str, depth: u64, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<(bool, String)> = entries
        .filter_map(std::result::Result::ok)
        .map(|e| {
            (
                !e.file_type().is_ok_and(|t| t.is_dir()),
                e.file_name().to_string_lossy().into_owned(),
            )
        })
        .collect();
    entries.sort();
    for (is_file, name) in entries {
        if out.len() >= LIST_ENTRIES || cx.token.is_cancelled() {
            return;
        }
        let relative = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        if name == ".git" || cx.ignore.ignores(&relative) {
            continue;
        }
        out.push(format!("{relative}{}", if is_file { "" } else { "/" }));
        if !is_file && depth > 1 {
            list(cx, &dir.join(&name), &relative, depth - 1, out);
        }
    }
}

impl AgentTool for ListDir {
    fn spec(&self) -> ToolSpec {
        spec(
            "list_dir",
            "List a folder of the project: folders end with a slash. Paths are relative to the \
             project root; leave path out for the root. depth (1 to 3) also lists subfolders.",
            Risk::Read,
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "depth": { "type": "integer", "minimum": 1, "maximum": LIST_DEPTH }
                },
                "additionalProperties": false
            }),
        )
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let ListInput { path, depth } = input(value)?;
        let (dir, relative) = resolve(cx, path.as_deref().unwrap_or("."))?;
        if !dir.is_dir() {
            return Err(Error::new("ai.tool-not-found").with("path", relative));
        }
        let prefix = if relative == "." {
            ""
        } else {
            relative.as_str()
        };
        let mut entries = Vec::new();
        list(
            cx,
            &dir,
            prefix,
            depth.unwrap_or(1).clamp(1, LIST_DEPTH),
            &mut entries,
        );
        let mut text = if entries.is_empty() {
            "(empty folder)".to_string()
        } else {
            entries.join("\n")
        };
        if entries.len() >= LIST_ENTRIES {
            text.push_str("\n(more entries left out; list a subfolder)");
        }
        Ok(ToolAnswer {
            text,
            files: Vec::new(),
            undo: None,
            ..ToolAnswer::default()
        })
    }
}

/// The built-in tools.
pub fn builtin() -> Vec<Arc<dyn AgentTool>> {
    vec![Arc::new(ReadFile::default()), Arc::new(ListDir)]
}

#[cfg(test)]
#[path = "ai_tools_test.rs"]
mod tests;
