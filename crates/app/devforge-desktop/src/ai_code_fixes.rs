//! The agent's tools for what an IDE does to code by itself: formatting a file, the quick fixes
//! of a problem (missing and unused imports among them) and extracting a piece of code.

use std::path::Path;
use std::sync::Arc;

use devforge_ai::agent::{Risk, ToolSpec};
use devforge_base::{Error, Result};
use devforge_refactor::{ChangeSet, Operation, Severity};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::ai_code_tools::{Code, Question, answer, find_symbol, input, spec, text_of};
use crate::ai_ide_tools::{FileText, Ide, clip, protected, write_files};
use crate::ai_tools::{AgentTool, ToolAnswer, ToolCx, resolve};

/// Applies the change set in `found`, what the IDE answered, within the bounds of a change the
/// model writes itself. With `strict`, a warning keeps it from being done as an error does.
/// Errors: `ai.tool-refactor-refused` (`reason`), `unsupported` when there is no change set.
pub(crate) fn applied(
    code: &Code,
    cx: &ToolCx<'_>,
    found: &Value,
    strict: bool,
    unsupported: impl FnOnce() -> Error,
) -> Result<ToolAnswer> {
    let refused = |reason: &str| Error::new("ai.tool-refactor-refused").with("reason", reason);
    if let Some(problem) = found["problem"].as_str() {
        return Err(refused(problem));
    }
    if found["changeSet"].is_null() {
        return Err(unsupported());
    }
    let set: ChangeSet =
        serde_json::from_value(found["changeSet"].clone()).map_err(|e| refused(&e.to_string()))?;
    let mut files = Vec::new();
    for change in &set.changes {
        let mut touched = vec![&change.path];
        if let Operation::Move { to } = &change.operation {
            touched.push(to);
        }
        for path in touched {
            let (file, relative) = resolve(cx, &path.to_string_lossy())?;
            protected(cx.root, &file, &relative)?;
            if !files.contains(&relative) {
                files.push(relative);
            }
        }
    }
    if set.changes.is_empty() {
        return Ok(answer("Nothing to change.".into(), files));
    }
    let against: Vec<String> = set
        .conflicts
        .iter()
        .map(|c| serde_json::to_string(c).unwrap_or_default())
        .collect();
    let stops = strict || set.conflicts.iter().any(|c| c.severity == Severity::Error);
    if stops && !against.is_empty() {
        return Err(refused(&clip(&against.join("\n"))));
    }
    let undo = (code.apply)(set)?;
    let mut text = format!("Changed {} file(s):\n{}", files.len(), files.join("\n"));
    if !against.is_empty() {
        text.push_str(&format!("\nTo look at:\n{}", clip(&against.join("\n"))));
    }
    Ok(ToolAnswer {
        text,
        files: Vec::new(),
        undo: Some(undo),
        ..ToolAnswer::default()
    })
}

fn utf16(text: &str, at: usize) -> usize {
    text[..at].encode_utf16().count()
}

/// Formats a file as the IDE's Format does.
pub struct FormatFile(pub Arc<Code>, pub Arc<Ide>);

#[derive(Deserialize)]
struct FormatInput {
    path: String,
}

impl AgentTool for FormatFile {
    fn spec(&self) -> ToolSpec {
        spec(
            "format_file",
            "Format a file as the IDE's Format does, in the project's style. Not every kind of \
             file has a formatter; a file with syntax errors is left as it is.",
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
        let FormatInput { path } = input(value)?;
        let (file, relative) = resolve(cx, &path)?;
        protected(cx.root, &file, &relative)?;
        let before = text_of(cx, &file, &relative)?;
        // Formatters see lines as editors hold them.
        let windows = before.contains("\r\n");
        let after = if windows {
            (self.0.format)(&file, &before.replace("\r\n", "\n"))?.map(|t| t.replace('\n', "\r\n"))
        } else {
            (self.0.format)(&file, &before)?
        };
        let Some(after) = after.filter(|after| *after != before) else {
            return Ok(answer("It is formatted already.".into(), vec![relative]));
        };
        let written = FileText {
            path: relative.clone(),
            before: Some(before),
            after: Some(after),
        };
        let undo = write_files(&self.1, cx, &[written])?
            .map_err(|_| Error::new("ai.tool-changed-meanwhile").with("path", &*relative))?;
        Ok(ToolAnswer {
            text: format!("Formatted {relative}."),
            undo: Some(undo),
            ..ToolAnswer::default()
        })
    }
}

/// Lists and makes the quick fixes of a problem.
pub struct FixProblem(pub Arc<Code>);

#[derive(Deserialize)]
struct FixInput {
    path: String,
    line: usize,
    #[serde(default)]
    symbol: Option<String>,
    #[serde(default)]
    fix: Option<String>,
}

impl AgentTool for FixProblem {
    fn spec(&self) -> ToolSpec {
        spec(
            "fix_problem",
            "The quick fixes the IDE has for the problems on a line (see get_diagnostics), such \
             as importing a class or removing unused imports. Without fix it lists them, with \
             their ids; with the id of one as fix it makes that one. symbol: the name the \
             problem is about, when the line has several.",
            Risk::Edit,
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "minLength": 1 },
                    "line": { "type": "integer", "minimum": 1 },
                    "symbol": { "type": "string", "minLength": 1 },
                    "fix": { "type": "string", "minLength": 1 }
                },
                "required": ["path", "line"],
                "additionalProperties": false
            }),
        )
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let FixInput {
            path,
            line,
            symbol,
            fix,
        } = input(value)?;
        let (file, relative) = resolve(cx, &path)?;
        let text = text_of(cx, &file, &relative)?;
        let start: usize = text
            .split_inclusive('\n')
            .take(line - 1)
            .map(str::len)
            .sum();
        let at = match &symbol {
            None => start,
            Some(symbol) => find_symbol(&text, symbol, Some(line)).ok_or_else(|| {
                Error::new("ai.tool-symbol-not-found")
                    .with("symbol", symbol.as_str())
                    .with("path", relative.as_str())
            })?,
        };
        let offset = utf16(&text, at);
        let none = || {
            Error::new("ai.tool-no-fix")
                .with("path", relative.as_str())
                .with("line", line)
        };
        if let Some(fix) = fix {
            let question = Question::Fix(fix);
            let found = (self.0.ask)(cx.root, &file, offset, &question, cx.token)?;
            return applied(&self.0, cx, &found, false, none);
        }
        let found = (self.0.ask)(cx.root, &file, offset, &Question::Fixes, cx.token)?;
        let fixes: Vec<String> = found["fixes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|fix| {
                let title = fix["title"].as_str().unwrap_or_default();
                Some(format!("- {}: {title}", fix["id"].as_str()?))
            })
            .collect();
        if fixes.is_empty() {
            return Err(none());
        }
        Ok(answer(fixes.join("\n"), vec![relative]))
    }
}

/// Extracts a piece of code into a declaration of its own.
pub struct ExtractCode(pub Arc<Code>);

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Into {
    Variable,
    Constant,
    Field,
    Parameter,
    Method,
}

impl Into {
    fn name(self) -> &'static str {
        match self {
            Self::Variable => "variable",
            Self::Constant => "constant",
            Self::Field => "field",
            Self::Parameter => "parameter",
            Self::Method => "method",
        }
    }
}

#[derive(Deserialize)]
struct ExtractInput {
    path: String,
    code: String,
    #[serde(default)]
    line: Option<usize>,
    into: Into,
    name: String,
    #[serde(default)]
    all: bool,
}

/// Where `code` is in `text`, in bytes: the only place, or the one on `line` (from 1).
/// Errors: `ai.tool-edit-not-found`, `ai.tool-edit-ambiguous` (`path`, `count`).
fn piece(text: &str, code: &str, line: Option<usize>, relative: &str) -> Result<usize> {
    let line_of = |at: usize| text[..at].matches('\n').count() + 1;
    let mut found: Vec<usize> = text.match_indices(code).map(|(at, _)| at).collect();
    if let Some(line) = line
        && found.len() > 1
    {
        found.retain(|at| line_of(*at) == line);
    }
    match found[..] {
        [] => Err(Error::new("ai.tool-edit-not-found").with("path", relative)),
        [at] => Ok(at),
        _ => Err(Error::new("ai.tool-edit-ambiguous")
            .with("path", relative)
            .with("count", found.len())),
    }
}

impl AgentTool for ExtractCode {
    fn spec(&self) -> ToolSpec {
        spec(
            "extract_code",
            "Extract an expression into a variable, constant, field or parameter, or whole \
             statements (or an expression) into a method, as the language knows it: types, \
             arguments, imports and callers are taken care of. code is the text to extract \
             exactly as in the file, name that of what is made; all replaces the same \
             expression elsewhere in the method too. Not every language offers it.",
            Risk::Edit,
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "minLength": 1 },
                    "code": { "type": "string", "minLength": 1 },
                    "line": {
                        "type": "integer", "minimum": 1,
                        "description": "The line it begins on, when the file has it more than once."
                    },
                    "into": {
                        "type": "string",
                        "enum": ["variable", "constant", "field", "parameter", "method"]
                    },
                    "name": { "type": "string", "minLength": 1 },
                    "all": { "type": "boolean" }
                },
                "required": ["path", "code", "into", "name"],
                "additionalProperties": false
            }),
        )
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let asked: ExtractInput = input(value)?;
        let (file, relative) = resolve(cx, &asked.path)?;
        let text = text_of(cx, &file, &relative)?;
        let code = asked.code.trim();
        let start = piece(&text, code, asked.line, &relative)?;
        let question = Question::Extract {
            end: utf16(&text, start + code.len()),
            into: asked.into.name(),
            name: asked.name,
            all: asked.all,
        };
        let found = (self.0.ask)(cx.root, &file, utf16(&text, start), &question, cx.token)?;
        applied(&self.0, cx, &found, false, || {
            Error::new("ai.tool-extract-unsupported").with("path", relative.as_str())
        })
    }
}

/// `text` formatted; `None` when it is as it should be.
/// Errors: `ai.tool-no-formatter` (`path`), `ai.tool-format-refused` (`reason`).
pub type Format = dyn Fn(&Path, &str) -> Result<Option<String>> + Send + Sync;

#[cfg(test)]
#[path = "ai_code_fixes_test.rs"]
mod tests;
