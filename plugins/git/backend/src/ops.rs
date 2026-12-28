//! What the commit tool window does to a repository through git: read its status, compare a
//! changed file with the last commit, commit the files the user chose, and take changes back.

use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use devforge_base::{Error, Result};
use serde_json::{Value, json};

use crate::git::{Git, pathspecs};
use crate::repos::file_in;
use crate::status::{self, Change, Kind, State, Status};

/// The largest file shown in a comparison.
pub const MAX_COMPARED: usize = 5 * 1024 * 1024;

/// The status of the repository at `root`.
pub fn status(git: &Git, root: &Path) -> Result<Status> {
    git.text(root, status::ARGS, None)
        .map(|out| status::parse(&out))
}

/// A change as the window shows it.
pub fn change_view(root: &Path, change: &Change) -> Value {
    let file = file_in(root, &change.path);
    json!({
        "path": change.path,
        "orig": change.orig,
        "file": file,
        "state": change.state(),
        "kind": change.kind,
        "staged": change.index != '.' && change.kind == Kind::Tracked,
    })
}

/// The changes of `status` named by `paths`; `git.change-unknown` for a path that has none.
pub(crate) fn chosen<'a>(status: &'a Status, paths: &[String]) -> Result<Vec<&'a Change>> {
    paths
        .iter()
        .map(|path| {
            status
                .changes
                .iter()
                .find(|change| &change.path == path)
                .ok_or_else(|| Error::new("git.change-unknown").with("path", path.clone()))
        })
        .collect()
}

/// Text to compare: `git.binary` for what is not text, `git.too-large` past [`MAX_COMPARED`].
pub fn text_of(path: &str, bytes: Vec<u8>) -> Result<String> {
    if bytes.len() > MAX_COMPARED {
        return Err(Error::new("git.too-large").with("path", path));
    }
    if bytes.iter().take(8000).any(|byte| *byte == 0) {
        return Err(Error::new("git.binary").with("path", path));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The media type of the picture `path` names; `None` for a file that is none, or has a text.
fn picture_type(path: &str) -> Option<&'static str> {
    let ending = path.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ending.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        _ => return None,
    })
}

/// One side of a comparison of the file `path`, `bytes` being `None` where it is not there: its
/// text, or `{type, data}` (base64) for a picture, `null` where there is none.
pub fn side_of(path: &str, bytes: Option<Vec<u8>>) -> Result<Value> {
    let Some(media) = picture_type(path) else {
        return Ok(Value::String(bytes.map_or_else(
            || Ok(String::new()),
            |bytes| text_of(path, bytes),
        )?));
    };
    match bytes {
        None => Ok(Value::Null),
        Some(bytes) if bytes.len() > MAX_COMPARED => {
            Err(Error::new("git.too-large").with("path", path))
        }
        Some(bytes) => Ok(json!({ "type": media, "data": BASE64.encode(bytes) })),
    }
}

/// The changed file `path` in the last commit and now: `{path, state, before, after}`, each as
/// [`side_of`] gives it.
pub fn compare(git: &Git, root: &Path, path: &str) -> Result<Value> {
    let status = status(git, root)?;
    let change = chosen(&status, &[path.to_string()])?[0];
    let before = if change.in_head() {
        let old = change.orig.as_deref().unwrap_or(&change.path);
        let spec = format!("HEAD:{old}");
        // A picture that was another kind of file, or the other way round, is what it is now.
        side_of(
            &change.path,
            Some(git.run(root, &["cat-file", "blob", &spec], None)?),
        )?
    } else {
        side_of(&change.path, None)?
    };
    let after = match file_in(root, &change.path) {
        Some(file) if file.is_file() => {
            let bytes = std::fs::read(&file).map_err(|e| {
                Error::new("git.io")
                    .with("path", change.path.clone())
                    .with("reason", e.to_string())
            })?;
            side_of(&change.path, Some(bytes))?
        }
        _ => side_of(&change.path, None)?,
    };
    Ok(json!({
        "path": change.path,
        "orig": change.orig,
        "state": change.state(),
        "before": before,
        "after": after,
    }))
}

/// The most of an untracked file a diff shows.
const NEW_FILE_LINES: usize = 200;

/// What committing `paths` would change, as a unified diff: tracked changes against the last
/// commit (or the index when there is none yet), then new files whole (their first lines).
pub fn diff(git: &Git, root: &Path, paths: &[String]) -> Result<String> {
    let status = status(git, root)?;
    let changes = chosen(&status, paths)?;
    let tracked: Vec<&Change> = changes
        .iter()
        .copied()
        .filter(|change| change.kind != Kind::Untracked)
        .collect();
    let mut out = String::new();
    if !tracked.is_empty() {
        let has_head = git
            .run(root, &["rev-parse", "--verify", "-q", "HEAD"], None)
            .is_ok();
        let base = if has_head { "HEAD" } else { "--cached" };
        let paths = commit_paths(&tracked);
        let mut args = vec!["diff", "--no-color", "--no-ext-diff", base, "--"];
        args.extend(paths.iter().map(String::as_str));
        out = git.text(root, &args, None)?;
    }
    for change in changes
        .iter()
        .filter(|change| change.kind == Kind::Untracked)
    {
        let Some(file) = file_in(root, &change.path).filter(|file| file.is_file()) else {
            continue;
        };
        let Ok(text) = std::fs::read(&file)
            .map_err(|_| ())
            .and_then(|bytes| text_of(&change.path, bytes).map_err(|_| ()))
        else {
            out.push_str(&format!("new file {} (not text)\n", change.path));
            continue;
        };
        out.push_str(&format!("--- /dev/null\n+++ b/{}\n", change.path));
        for line in text.lines().take(NEW_FILE_LINES) {
            out.push('+');
            out.push_str(line);
            out.push('\n');
        }
    }
    Ok(out)
}

/// The paths git is to commit for `changes`: each one's path, and its old one when renamed
/// (so the old name goes away in the same commit).
pub(crate) fn commit_paths(changes: &[&Change]) -> Vec<String> {
    let mut paths = Vec::new();
    for change in changes {
        paths.push(change.path.clone());
        if let Some(orig) = &change.orig {
            paths.push(orig.clone());
        }
    }
    paths
}

/// What a commit asks for.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CommitArgs {
    /// The issue the commit is for (`#12`), added to the message as `Refs: #12` unless the
    /// message names it.
    #[serde(default)]
    pub issue: Option<String>,
    pub message: String,
    /// The changed files to commit, as they are now; the others stay as they are.
    pub paths: Vec<String>,
    /// Replace the last commit instead.
    pub amend: bool,
}

/// The issue the branch checked out is for (`#12`), as the plugin that made the branch for it
/// kept it in the repository's settings (`branch.<name>.devforgeIssue`).
pub fn issue_of(git: &Git, root: &Path, branch: &str) -> Option<String> {
    let key = format!("branch.{branch}.devforgeIssue");
    let kept = git
        .text(root, &["config", "--local", "--get", &key], None)
        .ok()?;
    is_issue(kept.trim()).then(|| kept.trim().to_string())
}

fn is_issue(text: &str) -> bool {
    let number = text.strip_prefix('#').unwrap_or_default();
    !number.is_empty() && number.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// `message` naming `issue`: as it is when it does already, else with `Refs: #12` among its
/// last lines.
fn naming(git: &Git, root: &Path, message: &str, issue: &str) -> Result<String> {
    let named = message.match_indices(issue).any(|(at, _)| {
        let next = message[at + issue.len()..].chars().next();
        next.is_none_or(|c| !c.is_ascii_alphanumeric())
    });
    if named || !is_issue(issue) {
        return Ok(message.to_string());
    }
    let trailer = format!("Refs: {issue}");
    let args = ["interpret-trailers", "--no-divider", "--trailer", &trailer];
    let input = format!("{}\n", message.trim_end());
    git.text(root, &args, Some(input.as_bytes()))
}

/// Commits the chosen files of the repository at `root` as they are now, with the message;
/// answers `{commit, summary}`. Files staged but not chosen stay staged and out of the commit.
///
/// During a merge, cherry-pick or revert the commit ends it: it takes all of the index (git
/// makes no partial commit then), the chosen files staged first, and may take no file. During a
/// rebase it fails with `git.operation-in-progress`: the rebase goes on instead.
pub fn commit(git: &Git, root: &Path, args: &CommitArgs, scratch: &Path) -> Result<Value> {
    if args.message.trim().is_empty() {
        return Err(Error::new("git.no-message"));
    }
    let operation = crate::conflicts::operation(git, root)?;
    if let Some(operation) = operation {
        if !operation.ends_with_commit() || args.amend {
            return Err(
                Error::new("git.operation-in-progress").with("operation", operation.command())
            );
        }
    } else if args.paths.is_empty() && !args.amend {
        return Err(Error::new("git.nothing-chosen"));
    }
    let status = status(git, root)?;
    let changes = chosen(&status, &args.paths)?;
    let conflicts = if operation.is_some() {
        status.changes.iter().collect::<Vec<_>>()
    } else {
        changes.clone()
    };
    if let Some(conflict) = conflicts.iter().find(|c| c.kind == Kind::Conflict) {
        return Err(Error::new("git.conflict").with("path", conflict.path.clone()));
    }
    let paths = if operation.is_some() {
        Vec::new()
    } else {
        commit_paths(&changes)
    };
    // Staged as they are now; a renamed file's old name is already gone from the index.
    let added: Vec<&str> = changes.iter().map(|c| c.path.as_str()).collect();
    if !added.is_empty() {
        let input = pathspecs(&added);
        git.run(
            root,
            &["add", "-A", "--pathspec-from-file=-", "--pathspec-file-nul"],
            Some(&input),
        )?;
    }
    std::fs::create_dir_all(scratch).map_err(|e| {
        Error::new("git.io")
            .with("path", scratch.display().to_string())
            .with("reason", e.to_string())
    })?;
    let message = match &args.issue {
        Some(issue) => naming(git, root, &args.message, issue)?,
        None => args.message.clone(),
    };
    let file = scratch.join(format!("message-{}.txt", std::process::id()));
    std::fs::write(&file, message.as_bytes()).map_err(|e| {
        Error::new("git.io")
            .with("path", file.display().to_string())
            .with("reason", e.to_string())
    })?;
    let message = file.display().to_string();
    let mut command = vec!["commit", "--cleanup=whitespace", "-F", message.as_str()];
    if operation.is_none() {
        command.insert(1, "--only");
    }
    if args.amend {
        command.push("--amend");
    }
    let input = pathspecs(&paths);
    if !paths.is_empty() {
        command.extend(["--pathspec-from-file=-", "--pathspec-file-nul"]);
    }
    let done = git.run(root, &command, (!paths.is_empty()).then_some(&input[..]));
    let _ = std::fs::remove_file(&file);
    done?;
    let head = git.text(root, &["log", "-1", "--format=%H%x00%s"], None)?;
    let (commit, summary) = head
        .trim_end()
        .split_once('\0')
        .unwrap_or((head.trim(), ""));
    Ok(json!({ "commit": commit, "summary": summary }))
}

/// The message of the last commit, for amending it; empty before the first.
pub fn last_message(git: &Git, root: &Path) -> Result<String> {
    if status(git, root)?.branch.commit.is_none() {
        return Ok(String::new());
    }
    git.text(root, &["log", "-1", "--format=%B"], None)
        .map(|text| text.trim_end().to_string())
}

/// Takes the chosen changes back to the last commit: a changed or deleted file as it was, an
/// added or renamed one no longer tracked (left on disk), an unversioned one deleted.
/// Conflicts are left alone (`git.conflict`).
pub fn rollback(git: &Git, root: &Path, paths: &[String]) -> Result<()> {
    let status = status(git, root)?;
    let changes = chosen(&status, paths)?;
    if let Some(conflict) = changes.iter().find(|c| c.kind == Kind::Conflict) {
        return Err(Error::new("git.conflict").with("path", conflict.path.clone()));
    }
    let mut untrack = Vec::new();
    let mut restore = Vec::new();
    for change in &changes {
        match change.state() {
            State::Unversioned => {
                if let Some(file) = file_in(root, &change.path) {
                    std::fs::remove_file(&file).map_err(|e| {
                        Error::new("git.io")
                            .with("path", change.path.clone())
                            .with("reason", e.to_string())
                    })?;
                }
            }
            State::Added => untrack.push(change.path.clone()),
            State::Renamed => {
                untrack.push(change.path.clone());
                restore.extend(change.orig.clone());
            }
            _ => restore.push(change.path.clone()),
        }
    }
    if !untrack.is_empty() {
        let input = pathspecs(&untrack);
        git.run(
            root,
            &[
                "rm",
                "--cached",
                "-q",
                "-f",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
            ],
            Some(&input),
        )?;
    }
    if !restore.is_empty() {
        let input = pathspecs(&restore);
        git.run(
            root,
            &[
                "restore",
                "--source=HEAD",
                "--staged",
                "--worktree",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
            ],
            Some(&input),
        )?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "ops_test.rs"]
mod tests;
