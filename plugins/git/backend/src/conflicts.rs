//! Merge conflicts: which operation left them (a merge, rebase, cherry-pick or revert), the
//! three versions of a conflicted file for the merge editor, and resolving it (with merged text,
//! or by taking one side), then aborting or going on with the operation.

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use serde::Serialize;
use serde_json::{Value, json};

use crate::git::{Git, pathspecs};
use crate::status::Kind;

/// An operation git stopped in the middle of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Operation {
    Merge,
    Rebase,
    CherryPick,
    Revert,
}

impl Operation {
    /// The git command that runs it.
    pub fn command(self) -> &'static str {
        match self {
            Operation::Merge => "merge",
            Operation::Rebase => "rebase",
            Operation::CherryPick => "cherry-pick",
            Operation::Revert => "revert",
        }
    }

    /// Whether a commit ends it (all of the index, git refuses partial commits then).
    pub fn ends_with_commit(self) -> bool {
        self != Operation::Rebase
    }
}

/// The repository's own folder (`.git`, or where a worktree's points).
pub(crate) fn git_dir(git: &Git, root: &Path) -> Result<PathBuf> {
    let out = git.text(root, &["rev-parse", "--absolute-git-dir"], None)?;
    Ok(PathBuf::from(out.trim_end_matches(['\n', '\r'])))
}

/// The operation git is in the middle of at `root`, if any.
pub fn operation(git: &Git, root: &Path) -> Result<Option<Operation>> {
    let dir = git_dir(git, root)?;
    Ok(
        if dir.join("rebase-merge").is_dir() || dir.join("rebase-apply").is_dir() {
            Some(Operation::Rebase)
        } else if dir.join("MERGE_HEAD").is_file() {
            Some(Operation::Merge)
        } else if dir.join("CHERRY_PICK_HEAD").is_file() {
            Some(Operation::CherryPick)
        } else if dir.join("REVERT_HEAD").is_file() {
            Some(Operation::Revert)
        } else {
            None
        },
    )
}

/// A name for `revision`: a branch or tag pointing at it, else its short hash.
fn name_of(git: &Git, root: &Path, revision: &str) -> Option<String> {
    let name = git
        .text(
            root,
            &["name-rev", "--name-only", "--no-undefined", revision],
            None,
        )
        .ok()
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty());
    name.or_else(|| {
        git.text(root, &["rev-parse", "--short", revision], None)
            .ok()
            .map(|n| n.trim().to_string())
    })
}

/// Fails with `git.not-conflicted` unless `path` is conflicted at `root`.
fn check_conflicted(git: &Git, root: &Path, path: &str) -> Result<()> {
    let status = crate::ops::status(git, root)?;
    if status
        .changes
        .iter()
        .any(|c| c.path == path && c.kind == Kind::Conflict)
    {
        Ok(())
    } else {
        Err(Error::new("git.not-conflicted").with("path", path))
    }
}

/// The text of index stage `stage` (1 the base, 2 ours, 3 theirs) of `path`; `None` when the
/// file is not in that stage (added on one side only, or deleted on one).
fn stage(git: &Git, root: &Path, stage: u8, path: &str) -> Result<Option<String>> {
    let spec = format!(":{stage}:{path}");
    match git.run(root, &["cat-file", "blob", &spec], None) {
        Ok(bytes) => crate::ops::text_of(path, bytes).map(Some),
        Err(error) if error.code() == "git.failed" => Ok(None),
        Err(error) => Err(error),
    }
}

/// The three versions of conflicted `path`, and names for the two sides: `{base, ours, theirs,
/// oursName, theirsName, operation}`; a version the file is missing from is `null`.
pub fn sides(git: &Git, root: &Path, path: &str) -> Result<Value> {
    check_conflicted(git, root, path)?;
    let operation = operation(git, root)?;
    let head = name_of(git, root, "HEAD");
    let incoming = match operation {
        Some(Operation::Merge) => name_of(git, root, "MERGE_HEAD"),
        Some(Operation::CherryPick) => name_of(git, root, "CHERRY_PICK_HEAD"),
        Some(Operation::Revert) => name_of(git, root, "REVERT_HEAD"),
        Some(Operation::Rebase) => git_dir(git, root)
            .ok()
            .and_then(|dir| {
                std::fs::read_to_string(dir.join("rebase-merge").join("stopped-sha"))
                    .or_else(|_| {
                        std::fs::read_to_string(dir.join("rebase-apply").join("original-commit"))
                    })
                    .ok()
            })
            .and_then(|sha| name_of(git, root, sha.trim())),
        None => None,
    };
    Ok(json!({
        "base": stage(git, root, 1, path)?,
        "ours": stage(git, root, 2, path)?,
        "theirs": stage(git, root, 3, path)?,
        "oursName": head,
        "theirsName": incoming,
        "operation": operation,
    }))
}

/// Resolves conflicted `path` with `text`: writes it and marks it resolved.
pub fn resolve(git: &Git, root: &Path, path: &str, text: &str) -> Result<()> {
    check_conflicted(git, root, path)?;
    let file = crate::repos::file_in(root, path)
        .ok_or_else(|| Error::new("git.change-unknown").with("path", path))?;
    std::fs::write(&file, text.as_bytes()).map_err(|e| {
        Error::new("git.io")
            .with("path", file.display().to_string())
            .with("reason", e.to_string())
    })?;
    git.run(
        root,
        &["add", "--pathspec-from-file=-", "--pathspec-file-nul"],
        Some(&pathspecs(&[path])),
    )
    .map(|_| ())
}

/// Marks conflicted `paths` resolved as the user left them; none that still has a conflict in it.
pub fn mark(git: &Git, root: &Path, paths: &[String]) -> Result<()> {
    for path in paths {
        check_conflicted(git, root, path)?;
        let file = crate::repos::file_in(root, path)
            .ok_or_else(|| Error::new("git.change-unknown").with("path", path.as_str()))?;
        // A file that is gone is resolved by deleting it.
        let bytes = std::fs::read(&file).unwrap_or_default();
        if bytes.split(|b| *b == b'\n').any(is_marker) {
            return Err(Error::new("git.conflict-left").with("path", path.as_str()));
        }
    }
    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
    git.run(
        root,
        &["add", "--pathspec-from-file=-", "--pathspec-file-nul"],
        Some(&pathspecs(&paths)),
    )
    .map(|_| ())
}

/// Whether `line` begins or ends a conflict.
fn is_marker(line: &[u8]) -> bool {
    line.starts_with(b"<<<<<<< ") || line.starts_with(b">>>>>>> ")
}

/// Which side a whole file takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Ours,
    Theirs,
}

/// Resolves conflicted `paths` by taking `side` for each: its version, or deleting the file
/// when that side deleted it.
pub fn accept(git: &Git, root: &Path, paths: &[String], side: Side) -> Result<()> {
    for path in paths {
        check_conflicted(git, root, path)?;
    }
    let number = match side {
        Side::Ours => 2,
        Side::Theirs => 3,
    };
    let flag = match side {
        Side::Ours => "--ours",
        Side::Theirs => "--theirs",
    };
    for path in paths {
        let spec = format!(":{number}:{path}");
        let present = git.run(root, &["cat-file", "-e", &spec], None).is_ok();
        let input = pathspecs(&[path.as_str()]);
        if present {
            git.run(
                root,
                &[
                    "checkout",
                    flag,
                    "--pathspec-from-file=-",
                    "--pathspec-file-nul",
                ],
                Some(&input),
            )?;
            git.run(
                root,
                &["add", "--pathspec-from-file=-", "--pathspec-file-nul"],
                Some(&input),
            )?;
        } else {
            git.run(
                root,
                &[
                    "rm",
                    "-q",
                    "-f",
                    "--pathspec-from-file=-",
                    "--pathspec-file-nul",
                ],
                Some(&input),
            )?;
        }
    }
    Ok(())
}

/// Stops the operation in progress and puts things back as they were before it.
pub fn abort(git: &Git, root: &Path) -> Result<()> {
    let operation = operation(git, root)?.ok_or_else(|| Error::new("git.no-operation"))?;
    git.run(root, &[operation.command(), "--abort"], None)
        .map(|_| ())
}

/// Goes on with the operation in progress once its conflicts are resolved, keeping the
/// messages git prepared (no editor opens).
pub fn proceed(git: &Git, root: &Path) -> Result<()> {
    let operation = operation(git, root)?.ok_or_else(|| Error::new("git.no-operation"))?;
    let status = crate::ops::status(git, root)?;
    if let Some(conflict) = status.changes.iter().find(|c| c.kind == Kind::Conflict) {
        return Err(Error::new("git.conflict").with("path", conflict.path.clone()));
    }
    let args: &[&str] = match operation {
        Operation::Merge => &["commit", "--no-edit"],
        other => &[other.command(), "--continue"],
    };
    git.run_with(root, args, None, &[("GIT_EDITOR", ":")])
        .map(|_| ())
}

#[cfg(test)]
#[path = "conflicts_test.rs"]
mod tests;
