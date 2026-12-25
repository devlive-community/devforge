//! The tools the plugin gives the IDE's agent (`aiTool`): the repository's status, its diff and
//! its log, run with git in the workspace, and what it may do once the user approved: a new
//! branch, a commit and a push ([`act`]). Paths are relative to the workspace.

use std::path::{Component, Path, PathBuf};

use devforge_base::{Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::git::Git;
use crate::{branches, ops, remotes, repos};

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

/// Something to do in a repository, as the agent asked for it.
#[derive(Debug)]
pub struct Act {
    pub root: PathBuf,
    kind: Kind,
}

#[derive(Debug)]
enum Kind {
    NewBranch(String),
    Commit {
        message: String,
        /// Relative to the repository.
        paths: Vec<String>,
    },
    Push(String),
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ActInput {
    repository: Option<String>,
    name: String,
    message: String,
    paths: Vec<String>,
    branch: String,
}

/// `path` of the workspace relative to the repository at `root`, with `/`.
fn within(workspace: &Path, root: &Path, path: &str) -> Result<String> {
    let invalid = || Error::new("git.agent-path").with("path", path);
    let relative = Path::new(path);
    let plain = |part: Component<'_>| matches!(part, Component::Normal(_) | Component::CurDir);
    if !relative.components().all(plain) {
        return Err(invalid());
    }
    let full: PathBuf = workspace.join(relative).components().collect();
    let inside = full.strip_prefix(root).map_err(|_| invalid())?;
    let parts: Vec<String> = inside
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    if parts.is_empty() {
        return Err(invalid());
    }
    Ok(parts.join("/"))
}

/// What `args` asks to change; none when its tool only reads. Errors:
/// `git.agent-repository` (`names`) when it is not clear which repository is meant,
/// `git.agent-path` (`path`).
pub fn asked(args: &Value) -> Result<Option<Act>> {
    let invalid =
        |e: serde_json::Error| Error::new("plugin.params.invalid").with("reason", e.to_string());
    let RunArgs {
        tool,
        input,
        workspace,
    } = serde_json::from_value(args.clone()).map_err(invalid)?;
    if !matches!(tool.as_str(), "git_new_branch" | "git_commit" | "git_push") {
        return Ok(None);
    }
    let input: ActInput = serde_json::from_value(input).map_err(invalid)?;
    let known = repos::repositories(&workspace);
    let wanted = input.repository.as_deref().map(str::trim);
    let found = match (wanted, known.as_slice()) {
        (None, [only]) => Some(only.clone()),
        (None, _) => None,
        (Some(name), _) => {
            let folder: PathBuf = workspace.join(name).components().collect();
            known.iter().find(|root| **root == folder).cloned()
        }
    };
    let root = found.ok_or_else(|| {
        let names: Vec<String> = known
            .iter()
            .map(|root| root.strip_prefix(&workspace).unwrap_or(root))
            .map(|root| root.display().to_string())
            .collect();
        Error::new("git.agent-repository").with("names", names.join(", "))
    })?;
    let kind = match tool.as_str() {
        "git_new_branch" => Kind::NewBranch(input.name),
        "git_push" => Kind::Push(input.branch),
        _ => Kind::Commit {
            message: input.message,
            paths: input
                .paths
                .iter()
                .map(|path| within(&workspace, &root, path))
                .collect::<Result<_>>()?,
        },
    };
    Ok(Some(Act { root, kind }))
}

/// Does `act`; `scratch` is where a commit's message is put on its way. Errors besides git's
/// own: `git.agent-unchanged` (`path`), `git.agent-branch` (`branch`, the one checked out).
pub fn act(git: &Git, act: &Act, scratch: &Path, auth: &remotes::Auth) -> Result<Value> {
    let root = &act.root;
    let text = match &act.kind {
        Kind::NewBranch(name) => {
            branches::create(git, root, name, None, true)?;
            format!("Switched to the new branch {name}.")
        }
        Kind::Commit { message, paths } => {
            let status = ops::status(git, root)?;
            let mut chosen: Vec<String> = Vec::new();
            for path in paths {
                let under = format!("{path}/");
                let before = chosen.len();
                for change in &status.changes {
                    let meant = change.path == *path || change.path.starts_with(&under);
                    if meant && !chosen.contains(&change.path) {
                        chosen.push(change.path.clone());
                    }
                }
                let named = chosen.iter().any(|c| c == path || c.starts_with(&under));
                if chosen.len() == before && !named {
                    return Err(Error::new("git.agent-unchanged").with("path", path.as_str()));
                }
            }
            let args = ops::CommitArgs {
                issue: status
                    .branch
                    .name
                    .as_deref()
                    .and_then(|branch| ops::issue_of(git, root, branch)),
                message: message.clone(),
                paths: chosen.clone(),
                amend: false,
            };
            let done = ops::commit(git, root, &args, scratch)?;
            let hash: String = done["commit"]
                .as_str()
                .unwrap_or_default()
                .chars()
                .take(10)
                .collect();
            format!(
                "Committed {hash} with {} file(s): {}",
                chosen.len(),
                chosen.join(", ")
            )
        }
        Kind::Push(branch) => {
            let checked_out = ops::status(git, root)?.branch.name.unwrap_or_default();
            if checked_out != *branch {
                return Err(Error::new("git.agent-branch").with("branch", checked_out));
            }
            let going = remotes::outgoing(git, root)?["total"].as_u64().unwrap_or(0);
            let done = remotes::push(git, root, false, auth)?;
            format!(
                "Pushed {going} commit(s) to {} on {}.",
                done["branch"].as_str().unwrap_or_default(),
                done["remote"].as_str().unwrap_or_default()
            )
        }
    };
    Ok(json!({ "text": text }))
}

#[cfg(test)]
#[path = "agent_test.rs"]
mod tests;
