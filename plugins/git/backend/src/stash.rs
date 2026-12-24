//! Changes put aside: the files the user chose go to git's stash, back to the last commit in
//! the working tree, and are applied again later.
//!
//! A stash is named by its commit, not by its place in the list, which moves as others come
//! and go.

use std::path::Path;

use devforge_base::{Error, Result};
use serde_json::{Value, json};

use crate::commits::conflicted;
use crate::git::{Git, pathspecs};
use crate::history;
use crate::ops;
use crate::status::Kind;

/// What a stash is to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    /// Its changes come back; it stays.
    Apply,
    /// Its changes come back and it goes away, unless they conflict.
    Pop,
    /// It goes away.
    Drop,
}

/// Splits what git calls a stash (`On main: message`, `WIP on main: 1234567 subject`) into its
/// branch and message; no message for one made without.
fn described(subject: &str) -> (Option<&str>, Option<&str>) {
    if let Some((branch, message)) = subject
        .strip_prefix("On ")
        .and_then(|rest| rest.split_once(": "))
    {
        return (Some(branch), Some(message));
    }
    match subject
        .strip_prefix("WIP on ")
        .and_then(|rest| rest.split_once(": "))
    {
        Some((branch, _)) => (Some(branch), None),
        None => (None, Some(subject)),
    }
}

/// The stashes, newest first: `{stashes: [{hash, time, branch, message}]}`.
pub fn list(git: &Git, root: &Path) -> Result<Value> {
    let out = git.text(
        root,
        &["stash", "list", "--format=%H%x1f%at%x1f%gs%x1e"],
        None,
    )?;
    let stashes: Vec<Value> = out
        .split('\u{1e}')
        .filter_map(|record| {
            let mut fields = record.trim_start_matches('\n').splitn(3, '\u{1f}');
            let (hash, time, subject) = (fields.next()?, fields.next()?, fields.next()?);
            let (branch, message) = described(subject);
            Some(json!({
                "hash": hash,
                "time": time.parse::<i64>().unwrap_or(0),
                "branch": branch,
                "message": message,
            }))
        })
        .collect();
    Ok(json!({ "stashes": stashes }))
}

/// Puts the changed files `paths` aside, new ones too. The others stay as they are, staged or
/// not.
///
/// Git would record whatever else is staged as well, and fails halfway on a renamed file. So
/// nothing is staged while it runs, and what was is staged again afterwards.
pub fn push(git: &Git, root: &Path, message: &str, paths: &[String]) -> Result<()> {
    if paths.is_empty() {
        return Err(Error::new("git.nothing-chosen"));
    }
    let status = ops::status(git, root)?;
    let changes = ops::chosen(&status, paths)?;
    if let Some(conflict) = status.changes.iter().find(|c| c.kind == Kind::Conflict) {
        return Err(Error::new("git.conflict").with("path", conflict.path.clone()));
    }
    let input = pathspecs(&ops::commit_paths(&changes));
    let index = git.text(root, &["write-tree"], None)?;
    git.run(root, &["reset", "-q"], None)?;
    let mut args = vec!["stash", "push", "-q", "--include-untracked"];
    if !message.trim().is_empty() {
        args.extend(["-m", message.trim()]);
    }
    args.extend(["--pathspec-from-file=-", "--pathspec-file-nul"]);
    let stashed = git.run(root, &args, Some(&input));
    git.run(root, &["read-tree", index.trim()], None)?;
    stashed?;
    // The files put aside are as in the last commit, in the index too.
    git.run(
        root,
        &[
            "reset",
            "-q",
            "--pathspec-from-file=-",
            "--pathspec-file-nul",
        ],
        Some(&input),
    )
    .map(|_| ())
}

/// Where the stash `hash` is in the list now, as git names it; `git.stash-unknown` when it is
/// gone.
fn place(git: &Git, root: &Path, hash: &str) -> Result<String> {
    let out = git.text(root, &["stash", "list", "--format=%H"], None)?;
    out.lines()
        .position(|line| line == hash)
        .map(|at| format!("stash@{{{at}}}"))
        .ok_or_else(|| Error::new("git.stash-unknown"))
}

/// Does `action` with the stash `hash`: `{conflicts}`, true when its changes conflict with what
/// is there now; it is kept then.
pub fn act(git: &Git, root: &Path, hash: &str, action: Action) -> Result<Value> {
    let place = place(git, root, hash)?;
    let command = match action {
        Action::Apply => "apply",
        Action::Pop => "pop",
        Action::Drop => "drop",
    };
    let before = action != Action::Drop && conflicted(git, root)?;
    match git.run(root, &["stash", command, "-q", &place], None) {
        Ok(_) => Ok(json!({ "conflicts": false })),
        Err(_) if action != Action::Drop && !before && conflicted(git, root)? => {
            Ok(json!({ "conflicts": true }))
        }
        Err(error) => Err(error),
    }
}

/// A stash as the log window shows a commit, with the new files it holds, which git keeps in a
/// commit of their own: each file's `at` is the commit to compare it in.
pub fn details(git: &Git, root: &Path, hash: &str) -> Result<Value> {
    place(git, root, hash)?;
    let mut details = history::details(git, root, hash)?;
    let untracked = details["parents"][2].as_str().map(str::to_string);
    let (_, message) = described(details["message"].as_str().unwrap_or_default());
    details["message"] = json!(message);
    if let (Some(untracked), Some(files)) = (untracked, details["files"].as_array_mut()) {
        let new = history::details(git, root, &untracked)?;
        for file in new["files"].as_array().into_iter().flatten() {
            let mut file = file.clone();
            file["at"] = json!(untracked);
            files.push(file);
        }
    }
    Ok(details)
}

#[cfg(test)]
#[path = "stash_test.rs"]
mod tests;
