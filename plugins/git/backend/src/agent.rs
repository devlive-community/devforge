//! The tools the plugin gives the IDE's agent (`aiTool`): the repository's status, its diff and
//! its log, run with git in the workspace. Paths are relative to the workspace.

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::git::Git;

/// The most of a diff the agent gets.
const DIFF_CHARS: usize = 60_000;
const LOG_DEFAULT: u32 = 10;
const LOG_MOST: u32 = 50;

#[derive(Debug, Deserialize)]
struct RunArgs {
    tool: String,
    #[serde(default)]
    input: Value,
    workspace: PathBuf,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Input {
    path: Option<String>,
    staged: bool,
    #[serde(rename = "ref")]
    reference: Option<String>,
    limit: Option<u32>,
}

/// What git takes from the model: never an option, so nothing it says can add one.
fn plain<'a>(what: &str, value: &'a str) -> Result<&'a str> {
    if value.starts_with('-') || value.trim().is_empty() {
        return Err(Error::new("git.agent-input-invalid").with("field", what));
    }
    Ok(value)
}

fn cut(mut text: String) -> String {
    if text.len() > DIFF_CHARS {
        let mut end = DIFF_CHARS;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push_str("\n(the rest of the diff is left out; ask for one path)");
    }
    text
}

fn diff_args<'a>(input: &'a Input, extra: &[&'a str]) -> Result<Vec<&'a str>> {
    let mut args = vec!["diff", "--no-color", "--no-ext-diff", "--relative"];
    args.extend_from_slice(extra);
    if input.staged {
        args.push("--cached");
    }
    if let Some(reference) = &input.reference {
        args.push(plain("ref", reference)?);
    }
    args.push("--");
    if let Some(path) = &input.path {
        args.push(path);
    }
    Ok(args)
}

fn status(git: &Git, root: &Path, input: &Input) -> Result<Value> {
    let mut args = vec!["status", "--short", "--branch", "--"];
    if let Some(path) = &input.path {
        args.push(path);
    }
    let text = git.text(root, &args, None)?;
    Ok(json!({ "text": text }))
}

fn diff(git: &Git, root: &Path, input: &Input) -> Result<Value> {
    let text = git.text(root, &diff_args(input, &[])?, None)?;
    let names = git.text(root, &diff_args(input, &["--name-only"])?, None)?;
    let files: Vec<&str> = names.lines().filter(|l| !l.is_empty()).collect();
    let text = if text.trim().is_empty() {
        "(no differences)".to_string()
    } else {
        cut(text)
    };
    Ok(json!({ "text": text, "files": files }))
}

fn log(git: &Git, root: &Path, input: &Input) -> Result<Value> {
    let count = input
        .limit
        .unwrap_or(LOG_DEFAULT)
        .clamp(1, LOG_MOST)
        .to_string();
    let mut args = vec![
        "log",
        "-n",
        count.as_str(),
        "--date=short",
        "--format=%h %ad %an: %s",
        "--",
    ];
    if let Some(path) = &input.path {
        args.push(path);
    }
    let text = git.text(root, &args, None)?;
    Ok(json!({ "text": if text.trim().is_empty() { "(no commits)".to_string() } else { text } }))
}

/// Runs the tool `args` names.
pub fn run(git: &Git, args: Value) -> Result<Value> {
    let RunArgs {
        tool,
        input,
        workspace,
    } = serde_json::from_value(args)
        .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
    let input: Input = if input.is_null() {
        Input::default()
    } else {
        serde_json::from_value(input)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?
    };
    match tool.as_str() {
        "git_status" => status(git, &workspace, &input),
        "git_diff" => diff(git, &workspace, &input),
        "git_log" => log(git, &workspace, &input),
        _ => Err(Error::new("plugin.extension.unsupported").with("tool", tool)),
    }
}

#[cfg(test)]
#[path = "agent_test.rs"]
mod tests;
