//! The agent's IDE tools beyond reading a file: finding files and text, symbols, problems,
//! changing files through change sets (shown, undone and kept like any refactoring's) and
//! running a command in the project.
//!
//! Errors, read back by the model: `ai.tool-edit-not-found` (`path`), `ai.tool-edit-ambiguous`
//! (`path`, `count`), `ai.tool-exists` (`path`), `ai.tool-protected` (`path`),
//! `ai.tool-command-refused` (`command`), `ai.tool-command-failed` (`reason`), and those of
//! [`crate::ai_tools`].

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use devforge_ai::{Risk, ToolDef, ToolSpec};
use devforge_base::{CancellationToken, Error, Result};
use devforge_refactor::{ChangeSet, FileChange, Operation, TextChange, Undo};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::ai_paths::{Place, kept_home, place};
use crate::ai_tools::{AgentTool, ToolAnswer, ToolCx, resolve};
use crate::find_in_files::{FindQuery, Scope, find};
use crate::sessions::lock;

/// Files a search walks at most.
const WALK_FILES: usize = 50_000;
/// Files `find_files` answers at most.
const FOUND_FILES: usize = 200;
/// Matches `search_text` answers at most.
const FOUND_MATCHES: usize = 200;
const FOUND_SYMBOLS: usize = 50;
/// The most a command may take.
const COMMAND_SECONDS: u64 = 600;
const COMMAND_DEFAULT_SECONDS: u64 = 120;
/// The most of a command's output the model gets: its start and its end.
const OUTPUT_CHARS: usize = 20_000;

/// Files the agent never changes: they decide what the AI may do.
pub const PROTECTED: &[&str] = &[
    ".devforge/ai.toml",
    ".devforge/aiignore",
    ".devforge/mcp.json",
    // What other agents may do, and the programs they start.
    ".claude/settings.json",
    ".claude/settings.local.json",
    ".codex/config.toml",
    ".mcp.json",
];

/// A problem in an open file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// 1-based.
    pub line: usize,
    pub severity: String,
    pub message: String,
    pub source: Option<String>,
}

/// A declaration's name, file (absolute) and 1-based line, for a query and a limit.
pub type Symbols = dyn Fn(&Path, &str, usize) -> Vec<(String, PathBuf, u32)> + Send + Sync;
/// The problems of the open file at a path; none when it is not open.
pub type Problems = dyn Fn(&Path) -> Option<Vec<Problem>> + Send + Sync;
/// The files open in editors.
pub type OpenFiles = dyn Fn() -> Vec<PathBuf> + Send + Sync;
/// Applies a change set as a whole; its undo is the session's to keep.
pub type Apply = dyn Fn(ChangeSet) -> Result<Undo> + Send + Sync;

/// What the IDE lends the tools.
pub struct Ide {
    pub symbols: Box<Symbols>,
    pub problems: Box<Problems>,
    pub open_files: Box<OpenFiles>,
    pub apply: Box<Apply>,
}

impl std::fmt::Debug for Ide {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ide").finish_non_exhaustive()
    }
}

fn input<T: serde::de::DeserializeOwned>(value: &Value) -> Result<T> {
    serde_json::from_value(value.clone())
        .map_err(|e| Error::new("ai.tool-input-invalid").with("reason", e.to_string()))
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

fn answer(text: impl Into<String>) -> ToolAnswer {
    ToolAnswer {
        text: text.into(),
        files: Vec::new(),
        undo: None,
        ..ToolAnswer::default()
    }
}

fn changed(text: String, undo: Undo) -> ToolAnswer {
    ToolAnswer {
        text,
        files: Vec::new(),
        undo: Some(undo),
        ..ToolAnswer::default()
    }
}

/// The files under `dir` (relative `prefix`) that are not ignored: `(relative, name)`.
pub fn walk(
    ignore: &devforge_ai::Ignore,
    token: &CancellationToken,
    dir: &Path,
    prefix: &str,
    files: &mut Vec<(String, String)>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.filter_map(std::result::Result::ok).collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        if files.len() >= WALK_FILES || token.is_cancelled() {
            return;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let relative = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        if name == ".git" || ignore.ignores(&relative) {
            continue;
        }
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => walk(ignore, token, &entry.path(), &relative, files),
            Ok(kind) if kind.is_file() => files.push((relative, name)),
            _ => {}
        }
    }
}

fn files_under(cx: &ToolCx<'_>, path: Option<&str>) -> Result<(String, Vec<(String, String)>)> {
    let (dir, relative) = resolve(cx, path.unwrap_or("."))?;
    if !dir.is_dir() {
        return Err(Error::new("ai.tool-not-found").with("path", relative));
    }
    let prefix = if relative == "." {
        String::new()
    } else {
        relative
    };
    let mut files = Vec::new();
    walk(cx.ignore, cx.token, &dir, &prefix, &mut files);
    Ok((prefix, files))
}

/// What the glob `pattern` finds (`*` within a name, `**` across folders, `?`).
fn glob(pattern: &str) -> Option<regex::Regex> {
    let mut regex = String::from("(?i)^");
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '*' if chars.peek() == Some(&'*') => {
                chars.next();
                if chars.peek() == Some(&'/') {
                    chars.next();
                    regex.push_str("(?:.*/)?");
                } else {
                    regex.push_str(".*");
                }
            }
            '*' => regex.push_str("[^/]*"),
            '?' => regex.push_str("[^/]"),
            other => regex.push_str(&regex::escape(&other.to_string())),
        }
    }
    regex.push('$');
    regex::Regex::new(&regex).ok()
}

/// Finds files by name or path.
pub struct FindFiles;

#[derive(Deserialize)]
struct FindFilesInput {
    pattern: String,
    #[serde(default)]
    path: Option<String>,
}

impl AgentTool for FindFiles {
    fn spec(&self) -> ToolSpec {
        spec(
            "find_files",
            "Find files of the project by name or path. A pattern with * or ? is a glob over the \
             path relative to the root (** spans folders, a pattern without / matches the file \
             name); any other pattern is a case-insensitive part of the path.",
            Risk::Read,
            json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string", "minLength": 1 },
                    "path": { "type": "string" }
                },
                "required": ["pattern"],
                "additionalProperties": false
            }),
        )
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let FindFilesInput { pattern, path } = input(value)?;
        let (_, files) = files_under(cx, path.as_deref())?;
        let wild = pattern.contains(['*', '?']).then(|| glob(&pattern));
        let needle = pattern.to_lowercase();
        let found: Vec<&str> = files
            .iter()
            .filter(|(relative, name)| {
                let Some(glob) = &wild else {
                    return relative.to_lowercase().contains(&needle);
                };
                let looked_at = if pattern.contains('/') {
                    relative
                } else {
                    name
                };
                glob.as_ref().is_some_and(|glob| glob.is_match(looked_at))
            })
            .map(|(relative, _)| relative.as_str())
            .collect();
        let mut text = if found.is_empty() {
            "(no files found)".to_string()
        } else {
            found
                .iter()
                .take(FOUND_FILES)
                .copied()
                .collect::<Vec<_>>()
                .join("\n")
        };
        if found.len() > FOUND_FILES {
            text.push_str(&format!(
                "\n({} more; narrow the pattern)",
                found.len() - FOUND_FILES
            ));
        }
        Ok(answer(text))
    }
}

/// Searches the text of the project's files.
pub struct SearchText;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchInput {
    query: String,
    #[serde(default)]
    regex: bool,
    #[serde(default)]
    case_sensitive: bool,
    #[serde(default)]
    mask: Option<String>,
    #[serde(default)]
    path: Option<String>,
}

impl AgentTool for SearchText {
    fn spec(&self) -> ToolSpec {
        spec(
            "search_text",
            "Search the text of the project's files; answers path:line: text for each matching \
             line. regex takes a regular expression; mask limits the file names, e.g. \
             \"*.java, !*Test.java\"; path limits the search to a folder.",
            Risk::Read,
            json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "minLength": 1 },
                    "regex": { "type": "boolean" },
                    "caseSensitive": { "type": "boolean" },
                    "mask": { "type": "string" },
                    "path": { "type": "string" }
                },
                "required": ["query"],
                "additionalProperties": false
            }),
        )
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let SearchInput {
            query,
            regex,
            case_sensitive,
            mask,
            path,
        } = input(value)?;
        let (prefix, files) = files_under(cx, path.as_deref())?;
        let open = |path: &Path| (cx.open_text)(path);
        let scope = Scope {
            root: cx.root,
            files: &files,
            open_text: &open,
        };
        let query = FindQuery {
            query,
            case_sensitive,
            whole_word: false,
            regex,
            mask,
            directory: (!prefix.is_empty())
                .then(|| cx.root.join(&prefix).to_string_lossy().into_owned()),
            own_only: false,
            paths: None,
        };
        let mut lines = Vec::new();
        let mut matched_files = Vec::new();
        let summary = find(&scope, &query, cx.token, &mut |batch| {
            for file in batch {
                matched_files.push(file.relative.clone());
                for line in file.lines {
                    lines.push(format!(
                        "{}:{}: {}",
                        file.relative,
                        line.line + 1,
                        line.preview
                    ));
                }
            }
        })
        .map_err(|e| Error::new("ai.tool-input-invalid").with("reason", e.to_string()))?;
        let mut text = if lines.is_empty() {
            "(no matches)".to_string()
        } else {
            lines
                .iter()
                .take(FOUND_MATCHES)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
        };
        if lines.len() > FOUND_MATCHES || summary.limited {
            text.push_str(&format!(
                "\n({} matches in {} files in all; narrow the search)",
                summary.matches, summary.files
            ));
        }
        Ok(ToolAnswer {
            text,
            files: matched_files,
            undo: None,
            ..ToolAnswer::default()
        })
    }
}

/// Finds declarations by name.
pub struct SearchSymbols(pub Arc<Ide>);

#[derive(Deserialize)]
struct SymbolsInput {
    query: String,
}

impl AgentTool for SearchSymbols {
    fn spec(&self) -> ToolSpec {
        spec(
            "search_symbols",
            "Find declarations (classes, methods, fields…) of the project by name, from the IDE's \
             index; answers name, file and line of each.",
            Risk::Read,
            json!({
                "type": "object",
                "properties": { "query": { "type": "string", "minLength": 1 } },
                "required": ["query"],
                "additionalProperties": false
            }),
        )
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let SymbolsInput { query } = input(value)?;
        let found: Vec<String> = (self.0.symbols)(cx.root, &query, FOUND_SYMBOLS)
            .into_iter()
            .filter_map(|(name, file, line)| {
                let relative = file
                    .strip_prefix(cx.root)
                    .ok()?
                    .to_string_lossy()
                    .replace('\\', "/");
                (!cx.ignore.ignores(&relative)).then(|| format!("{name} — {relative}:{line}"))
            })
            .collect();
        Ok(answer(if found.is_empty() {
            "(no declarations found)".to_string()
        } else {
            found.join("\n")
        }))
    }
}

pub fn problem_lines(relative: &str, problems: Vec<Problem>) -> Vec<String> {
    problems
        .into_iter()
        .map(|problem| {
            format!(
                "{relative}:{}: {}: {}{}",
                problem.line,
                problem.severity,
                problem.message,
                problem
                    .source
                    .map(|s| format!(" ({s})"))
                    .unwrap_or_default()
            )
        })
        .collect()
}

pub fn told(lines: Vec<String>) -> String {
    if lines.is_empty() {
        "(no problems)".to_string()
    } else {
        lines.join("\n")
    }
}

/// The problems of the files of `root` open in editors, those `ignore` keeps home left out.
pub fn open_problems(ide: &Ide, root: &Path, ignore: &devforge_ai::Ignore) -> String {
    let mut lines = Vec::new();
    for file in (ide.open_files)() {
        let Ok(relative) = file.strip_prefix(root) else {
            continue;
        };
        let relative = relative.to_string_lossy().replace('\\', "/");
        if !kept_home(ignore, root, &relative) {
            lines.extend(problem_lines(
                &relative,
                (ide.problems)(&file).unwrap_or_default(),
            ));
        }
    }
    told(lines)
}

/// Refuses to change `file` (`relative` in the project at `root`) when it is, or leads to, one
/// of [`PROTECTED`]. Errors: `ai.tool-protected` (`path`).
pub fn protected(root: &Path, file: &Path, relative: &str) -> Result<()> {
    // Whatever the case: a file yet to be made is not told apart where names have none.
    let is_one = |path: &str| PROTECTED.iter().any(|p| p.eq_ignore_ascii_case(path));
    if is_one(relative) || matches!(place(root, file), Place::Inside(real) if is_one(&real)) {
        return Err(Error::new("ai.tool-protected").with("path", relative));
    }
    Ok(())
}

fn change_set(changes: Vec<FileChange>) -> ChangeSet {
    ChangeSet {
        title: "ai.agent.changeTitle".into(),
        changes,
        ..ChangeSet::default()
    }
}

fn current_text(cx: &ToolCx<'_>, file: &Path, relative: &str) -> Result<String> {
    if let Some(text) = (cx.open_text)(file) {
        return Ok(text);
    }
    if !file.is_file() {
        return Err(Error::new("ai.tool-not-found").with("path", relative));
    }
    std::fs::read_to_string(file).map_err(|e| {
        Error::new("ai.tool-io")
            .with("path", relative)
            .with("reason", e.to_string())
    })
}

/// A file as something outside the IDE leaves it: `None` where there is none.
#[derive(Debug, Clone, Deserialize)]
pub struct FileText {
    pub path: String,
    #[serde(default)]
    pub before: Option<String>,
    #[serde(default)]
    pub after: Option<String>,
}

/// The replacement that makes `before` into `after`, without what they begin and end with alike.
fn between(before: &str, after: &str) -> TextChange {
    let same = |a: Option<(char, char)>| a.filter(|(a, b)| a == b).map(|(a, _)| a.len_utf8());
    let mut start = 0;
    while let Some(len) = same(
        before[start..]
            .chars()
            .next()
            .zip(after[start..].chars().next()),
    ) {
        start += len;
    }
    let (left, right) = (&before[start..], &after[start..]);
    let mut tail = 0;
    while let Some(len) = same(
        left[..left.len() - tail]
            .chars()
            .next_back()
            .zip(right[..right.len() - tail].chars().next_back()),
    ) {
        tail += len;
    }
    let old = &left[..left.len() - tail];
    TextChange {
        id: String::new(),
        start,
        end: start + old.len(),
        old: Some(old.to_string()),
        text: right[..right.len() - tail].to_string(),
        category: devforge_refactor::Category::Code,
    }
}

/// Brings `files` into the project, all or none: `Err` names those that may not be changed or
/// are no longer as they were `before`.
pub fn write_files(
    ide: &Ide,
    cx: &ToolCx<'_>,
    files: &[FileText],
) -> Result<std::result::Result<Undo, Vec<String>>> {
    let mut changes = Vec::new();
    let mut refused = Vec::new();
    for file in files {
        let allowed = resolve(cx, &file.path)
            .and_then(|(path, relative)| protected(cx.root, &path, &relative).map(|()| path));
        let Ok(path) = allowed else {
            refused.push(file.path.clone());
            continue;
        };
        let now = if path.exists() {
            current_text(cx, &path, &file.path).ok()
        } else {
            None
        };
        if now != file.before || (now.is_none() && path.exists()) {
            refused.push(file.path.clone());
            continue;
        }
        let operation = match (&file.before, &file.after) {
            (Some(before), Some(after)) if before != after => Operation::Edit {
                edits: vec![between(before, after)],
            },
            (Some(_), None) => Operation::Delete,
            (None, Some(text)) => Operation::Create { text: text.clone() },
            _ => continue,
        };
        changes.push(FileChange {
            id: String::new(),
            path,
            operation,
        });
    }
    if !refused.is_empty() {
        return Ok(Err(refused));
    }
    if changes.is_empty() {
        return Ok(Ok(Undo::default()));
    }
    (ide.apply)(change_set(changes)).map(Ok)
}

/// Replaces a piece of a file's text.
pub struct EditFile(pub Arc<Ide>);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EditInput {
    path: String,
    old_text: String,
    new_text: String,
    #[serde(default)]
    replace_all: bool,
}

impl AgentTool for EditFile {
    fn spec(&self) -> ToolSpec {
        spec(
            "edit_file",
            "Change a file by replacing oldText with newText. oldText must be the file's text \
             exactly, whitespace included, and appear once (give more of the lines around it to \
             make it unique), unless replaceAll is true. Read the file first.",
            Risk::Edit,
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "minLength": 1 },
                    "oldText": { "type": "string", "minLength": 1 },
                    "newText": { "type": "string" },
                    "replaceAll": { "type": "boolean" }
                },
                "required": ["path", "oldText", "newText"],
                "additionalProperties": false
            }),
        )
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let EditInput {
            path,
            old_text,
            new_text,
            replace_all,
        } = input(value)?;
        let (file, relative) = resolve(cx, &path)?;
        protected(cx.root, &file, &relative)?;
        let text = current_text(cx, &file, &relative)?;
        let found: Vec<usize> = text.match_indices(&old_text).map(|(at, _)| at).collect();
        match found.len() {
            0 => return Err(Error::new("ai.tool-edit-not-found").with("path", relative)),
            1 => {}
            count if !replace_all => {
                return Err(Error::new("ai.tool-edit-ambiguous")
                    .with("path", relative)
                    .with("count", count));
            }
            _ => {}
        }
        let edits = found
            .iter()
            .map(|at| TextChange {
                id: String::new(),
                start: *at,
                end: at + old_text.len(),
                old: Some(old_text.clone()),
                text: new_text.clone(),
                category: devforge_refactor::Category::Code,
            })
            .collect();
        let undo = (self.0.apply)(change_set(vec![FileChange {
            id: String::new(),
            path: file,
            operation: Operation::Edit { edits },
        }]))?;
        Ok(ToolAnswer {
            text: format!("Changed {relative} ({} replacement(s)).", found.len()),
            files: vec![relative],
            undo: Some(undo),
            ..ToolAnswer::default()
        })
    }
}

/// Makes a file.
pub struct CreateFile(pub Arc<Ide>);

#[derive(Deserialize)]
struct CreateInput {
    path: String,
    text: String,
}

impl AgentTool for CreateFile {
    fn spec(&self) -> ToolSpec {
        spec(
            "create_file",
            "Make a new file with the given text; its folders are made too. Fails when the file \
             exists: change an existing file with edit_file.",
            Risk::Edit,
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "minLength": 1 },
                    "text": { "type": "string" }
                },
                "required": ["path", "text"],
                "additionalProperties": false
            }),
        )
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let CreateInput { path, text } = input(value)?;
        let (file, relative) = resolve(cx, &path)?;
        protected(cx.root, &file, &relative)?;
        if file.exists() {
            return Err(Error::new("ai.tool-exists").with("path", relative));
        }
        let undo = (self.0.apply)(change_set(vec![FileChange {
            id: String::new(),
            path: file,
            operation: Operation::Create { text },
        }]))?;
        Ok(changed(format!("Made {relative}."), undo))
    }
}

/// Moves or renames a file.
pub struct MoveFile(pub Arc<Ide>);

#[derive(Deserialize)]
struct MoveInput {
    from: String,
    to: String,
}

impl AgentTool for MoveFile {
    fn spec(&self) -> ToolSpec {
        spec(
            "move_file",
            "Move or rename a file. References to it are not updated: change them with edit_file.",
            Risk::Edit,
            json!({
                "type": "object",
                "properties": {
                    "from": { "type": "string", "minLength": 1 },
                    "to": { "type": "string", "minLength": 1 }
                },
                "required": ["from", "to"],
                "additionalProperties": false
            }),
        )
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let MoveInput { from, to } = input(value)?;
        let (source, from) = resolve(cx, &from)?;
        let (target, to) = resolve(cx, &to)?;
        protected(cx.root, &source, &from)?;
        protected(cx.root, &target, &to)?;
        if !source.is_file() {
            return Err(Error::new("ai.tool-not-found").with("path", from));
        }
        if target.exists() {
            return Err(Error::new("ai.tool-exists").with("path", to));
        }
        let undo = (self.0.apply)(change_set(vec![FileChange {
            id: String::new(),
            path: source,
            operation: Operation::Move { to: target },
        }]))?;
        Ok(changed(format!("Moved {from} to {to}."), undo))
    }
}

/// Deletes a file.
pub struct DeleteFile(pub Arc<Ide>);

#[derive(Deserialize)]
struct DeleteInput {
    path: String,
}

impl AgentTool for DeleteFile {
    fn spec(&self) -> ToolSpec {
        spec(
            "delete_file",
            "Delete a file. It can be brought back by undoing the change.",
            Risk::Edit,
            json!({
                "type": "object",
                "properties": { "path": { "type": "string", "minLength": 1 } },
                "required": ["path"],
                "additionalProperties": false
            }),
        )
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let DeleteInput { path } = input(value)?;
        let (file, relative) = resolve(cx, &path)?;
        protected(cx.root, &file, &relative)?;
        if !file.is_file() {
            return Err(Error::new("ai.tool-not-found").with("path", relative));
        }
        let undo = (self.0.apply)(change_set(vec![FileChange {
            id: String::new(),
            path: file,
            operation: Operation::Delete,
        }]))?;
        Ok(changed(format!("Deleted {relative}."), undo))
    }
}

/// Commands refused whoever approves them: they reach past the project or cannot be undone.
pub fn dangerous(command: &str) -> bool {
    let squeezed: String = command
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let words: Vec<&str> = squeezed
        .split(|c: char| c.is_whitespace() || matches!(c, ';' | '&' | '|' | '(' | ')'))
        .filter(|w| !w.is_empty())
        .collect();
    let has = |word: &str| words.contains(&word);
    has("sudo")
        || has("su")
        || has("mkfs")
        || has("shutdown")
        || has("reboot")
        || has("halt")
        || squeezed.contains(":(){")
        || squeezed.contains("dd if=")
        || squeezed.contains("> /dev/")
        || squeezed.contains("rm -rf /")
        || squeezed.contains("rm -rf ~")
        || squeezed.contains("rm -fr /")
        || squeezed.contains("rm -rf *")
        || squeezed.contains("rm -rf .")
        || squeezed.contains("git push --force")
        || squeezed.contains("git push -f")
        || ((squeezed.contains("curl") || squeezed.contains("wget"))
            && (squeezed.contains("| sh") || squeezed.contains("| bash")))
}

/// Keeps the start and the end of long output.
pub fn clip(text: &str) -> String {
    if text.chars().count() <= OUTPUT_CHARS {
        return text.to_string();
    }
    let half = OUTPUT_CHARS / 2;
    let head: String = text.chars().take(half).collect();
    let tail: Vec<char> = text.chars().rev().take(half).collect();
    let tail: String = tail.into_iter().rev().collect();
    format!("{head}\n(… output left out …)\n{tail}")
}

/// Runs a command in the project's root; with what the IDE runs, also in the background.
pub struct TerminalCommand(pub Option<Arc<crate::ai_code_tools::Code>>);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommandInput {
    command: String,
    #[serde(default)]
    timeout_seconds: Option<u64>,
    #[serde(default)]
    background: bool,
}

/// How long the output of a command that ended is waited for: what it left running may hold it.
const OUTPUT_GRACE: Duration = Duration::from_secs(2);
/// How long a command in the background is followed when the model says nothing: long enough
/// to see one fail at once.
const BACKGROUND_SECONDS: u64 = 5;

impl AgentTool for TerminalCommand {
    fn spec(&self) -> ToolSpec {
        let mut description = String::from(
            "Run a shell command in the project's root folder and get its exit code and output \
             (standard output and error together). Not interactive: the command gets no input. \
             Commands that reach past the project, such as sudo or deleting outside it, are \
             refused.",
        );
        if cfg!(windows) {
            description.push_str(
                " The shell is cmd.exe of Windows: use its commands and quotes, all on one line.",
            );
        }
        let mut properties = json!({
            "command": { "type": "string", "minLength": 1 },
            "timeoutSeconds": { "type": "integer", "minimum": 1, "maximum": COMMAND_SECONDS }
        });
        if self.0.is_some() {
            description.push_str(
                " With background, a command that does not end by itself, such as a server or a \
                 watcher, goes on in the IDE's Run window while you work: you get what it says in \
                 the first timeoutSeconds, then get_run_output tells more and stop_run ends it. \
                 Do not use & for that.",
            );
            properties["background"] = json!({ "type": "boolean" });
        }
        spec(
            "terminal_command",
            &description,
            Risk::Execute,
            json!({
                "type": "object",
                "properties": properties,
                "required": ["command"],
                "additionalProperties": false
            }),
        )
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let CommandInput {
            command,
            timeout_seconds,
            background,
        } = input(value)?;
        if dangerous(&command) {
            return Err(Error::new("ai.tool-command-refused").with("command", command));
        }
        let seconds = |default: u64| {
            Duration::from_secs(timeout_seconds.unwrap_or(default).clamp(1, COMMAND_SECONDS))
        };
        if background {
            let code = self
                .0
                .as_ref()
                .ok_or_else(|| Error::new("ai.tool-no-window"))?;
            let start = crate::ai_code_tools::Start::Command {
                line: command,
                sandbox: cx.sandbox.clone(),
            };
            let report = (code.run)(cx.root, &start, seconds(BACKGROUND_SECONDS), cx.token)?;
            let mut text = crate::ai_code_tools::told_report(&report);
            if !report.running && report.exit_code != Some(0) {
                text.push_str(crate::ai_sandbox::note(cx.sandbox.level));
            }
            return Ok(answer(text));
        }
        let limit = seconds(COMMAND_DEFAULT_SECONDS);
        let ran = run_line(cx.root, &command, &cx.sandbox, limit, cx.token)?;
        let mut text = ran.told(limit, cx.token);
        if ran.status.is_some_and(|status| !status.success()) {
            text.push_str(crate::ai_sandbox::note(cx.sandbox.level));
        }
        Ok(answer(text))
    }
}

/// How a command line went.
#[derive(Debug)]
pub struct Ran {
    /// None when it was stopped.
    pub status: Option<std::process::ExitStatus>,
    output: String,
    /// Whether something it had started went on after it, and was ended.
    left: bool,
}

impl Ran {
    /// What the model is told of it; `limit` and `token` are those it ran with.
    pub fn output(&self) -> &str {
        self.output.trim()
    }

    pub fn told(&self, limit: Duration, token: &CancellationToken) -> String {
        let mut head = match self.status {
            Some(status) => match status.code() {
                Some(code) => format!("Exit code {code}."),
                None => "Ended by a signal.".to_string(),
            },
            None if token.is_cancelled() => "Stopped by the user.".to_string(),
            None => format!("Stopped after {} seconds.", limit.as_secs()),
        };
        if self.left && self.status.is_some() {
            head.push_str(" What it left running was ended.");
        }
        if self.output.trim().is_empty() {
            format!("{head} No output.")
        } else {
            format!("{head} Output:\n{}", self.output)
        }
    }
}

/// Runs the shell's command line `line` in `root` until it ends, `limit` is over or `token` is
/// cancelled, with all it started, confined as `sandbox` says. Errors:
/// `ai.tool-command-failed` (`reason`), `ai.sandbox-unavailable`.
pub fn run_line(
    root: &Path,
    line: &str,
    sandbox: &devforge_ai::Confinement,
    limit: Duration,
    token: &CancellationToken,
) -> Result<Ran> {
    run_given(root, line, None, sandbox, limit, token)
}

/// [`run_line`] with `input` to read.
pub fn run_given(
    root: &Path,
    line: &str,
    input: Option<String>,
    sandbox: &devforge_ai::Confinement,
    limit: Duration,
    token: &CancellationToken,
) -> Result<Ran> {
    let failed =
        |e: std::io::Error| Error::new("ai.tool-command-failed").with("reason", e.to_string());
    let (program, arguments) = crate::ai_sandbox::command(
        root,
        &if cfg!(windows) {
            line.to_string()
        } else {
            format!("exec 2>&1\n{line}")
        },
        sandbox,
    )?;
    let mut shell = Command::new(program);
    devforge_base::programs::give(&mut shell, &arguments);
    // Its own group, so ending it reaches what it started.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut shell, 0);
    let mut child = devforge_base::programs::on_search_path(&mut shell)
        .current_dir(root)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        // One that does not read it is not waited for.
        std::thread::spawn(move || std::io::Write::write_all(&mut stdin, input.as_bytes()));
    }
    let written = Arc::new(Mutex::new(Vec::new()));
    let (read, ended) = std::sync::mpsc::channel::<()>();
    // Where the shell can, the line writes its errors to its output, in their order; then only
    // what keeps the line from running comes from the other.
    let stdout = child
        .stdout
        .take()
        .map(|s| Box::new(s) as Box<dyn Read + Send>);
    let stderr = child
        .stderr
        .take()
        .map(|s| Box::new(s) as Box<dyn Read + Send>);
    for mut stream in stdout.into_iter().chain(stderr) {
        let (written, read) = (Arc::clone(&written), read.clone());
        std::thread::spawn(move || {
            let mut piece = [0; 8192];
            while let Ok(count @ 1..) = stream.read(&mut piece) {
                lock(&written).extend_from_slice(&piece[..count]);
            }
            drop(read);
        });
    }
    drop(read);
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(failed)? {
            break Some(status);
        }
        if token.is_cancelled() || started.elapsed() > limit {
            crate::executions::terminate(child.id(), true);
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    // The channel closes with the outputs; it stays open while something left behind holds it.
    let left = ended.recv_timeout(OUTPUT_GRACE) == Err(RecvTimeoutError::Timeout);
    if left {
        crate::executions::terminate(child.id(), true);
    }
    let output = clip(&String::from_utf8_lossy(&lock(&written)));
    Ok(Ran {
        status,
        output,
        left,
    })
}

/// The tools that need the IDE, and the others of this module.
pub fn tools(ide: &Arc<Ide>) -> Vec<Arc<dyn AgentTool>> {
    vec![
        Arc::new(FindFiles),
        Arc::new(SearchText),
        Arc::new(SearchSymbols(Arc::clone(ide))),
        Arc::new(EditFile(Arc::clone(ide))),
        Arc::new(CreateFile(Arc::clone(ide))),
        Arc::new(MoveFile(Arc::clone(ide))),
        Arc::new(DeleteFile(Arc::clone(ide))),
        Arc::new(TerminalCommand(None)),
    ]
}

#[cfg(test)]
#[path = "ai_ide_tools_test.rs"]
mod tests;
