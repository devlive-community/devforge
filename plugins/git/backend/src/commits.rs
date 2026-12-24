//! What the log window does with one commit: applying it to the branch checked out
//! (cherry-pick), undoing it with a new commit (revert), moving the branch to it (reset) and
//! checking it out by itself.

use std::path::Path;

use devforge_base::{Error, Result};
use serde_json::{Value, json};

use crate::conflicts::{self, Operation};
use crate::git::Git;
use crate::history::hash_like;
use crate::status::Kind;

/// What a reset does with the files and the index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reset {
    /// Both stay: what the commits left out changed is staged.
    Soft,
    /// The files stay; nothing is staged.
    Mixed,
    /// Both become the commit's; changes not committed are lost.
    Hard,
}

/// Fails with `git.commit-unknown` unless `hash` is one of the repository's commits; its parents.
pub(crate) fn parents(git: &Git, root: &Path, hash: &str) -> Result<Vec<String>> {
    let unknown = || Error::new("git.commit-unknown").with("commit", hash);
    if !hash_like(hash) {
        return Err(unknown());
    }
    let out = git
        .text(root, &["show", "-s", "--format=%P", hash], None)
        .map_err(|_| unknown())?;
    Ok(out.split_whitespace().map(str::to_string).collect())
}

/// Fails with `git.operation-in-progress` in the middle of a merge, rebase and so on.
pub(crate) fn check_idle(git: &Git, root: &Path) -> Result<()> {
    match conflicts::operation(git, root)? {
        Some(operation) => {
            Err(Error::new("git.operation-in-progress").with("operation", operation.command()))
        }
        None => Ok(()),
    }
}

/// Whether the repository has conflicts to resolve.
pub(crate) fn conflicted(git: &Git, root: &Path) -> Result<bool> {
    let status = crate::ops::status(git, root)?;
    Ok(status.changes.iter().any(|c| c.kind == Kind::Conflict))
}

/// Runs `operation` (a cherry-pick or a revert) for `hash`: `{conflicts}`, true when it stopped
/// on conflicts to resolve. One that would change nothing leaves nothing behind and fails with
/// `git.no-effect`; a merge has no single change to take and fails with `git.merge-commit`.
fn replay(git: &Git, root: &Path, operation: Operation, hash: &str) -> Result<Value> {
    if parents(git, root, hash)?.len() > 1 {
        return Err(Error::new("git.merge-commit").with("commit", hash));
    }
    check_idle(git, root)?;
    let command = operation.command();
    let args: &[&str] = match operation {
        Operation::Revert => &[command, "--no-edit", hash],
        _ => &[command, hash],
    };
    let Err(error) = git.run_with(root, args, None, &[("GIT_EDITOR", ":")]) else {
        return Ok(json!({ "conflicts": false }));
    };
    if conflicts::operation(git, root)?.is_none() {
        return Err(error);
    }
    if conflicted(git, root)? {
        return Ok(json!({ "conflicts": true }));
    }
    let empty = git
        .run(root, &["diff", "--cached", "--quiet", "HEAD"], None)
        .is_ok();
    if empty {
        git.run(root, &[command, "--skip"], None)?;
        return Err(Error::new("git.no-effect").with("commit", hash));
    }
    // Stopped by something else (a hook, say): the commit window shows it under way.
    Err(error)
}

/// Applies what `hash` changed to the branch checked out, as a new commit.
pub fn cherry_pick(git: &Git, root: &Path, hash: &str) -> Result<Value> {
    replay(git, root, Operation::CherryPick, hash)
}

/// Undoes what `hash` changed with a new commit.
pub fn revert(git: &Git, root: &Path, hash: &str) -> Result<Value> {
    replay(git, root, Operation::Revert, hash)
}

/// What a reset to `hash` takes off the branch: `{leaving, pushed}`, how many commits, and how
/// many of them a remote has already (as far as the last fetch knows).
pub fn leaving(git: &Git, root: &Path, hash: &str) -> Result<Value> {
    parents(git, root, hash)?;
    let not = format!("^{hash}");
    let count = |more: &[&str]| -> Result<usize> {
        let mut args = vec!["rev-list", "--count", "HEAD", &not];
        args.extend_from_slice(more);
        let out = git.text(root, &args, None)?;
        Ok(out.trim().parse().unwrap_or(0))
    };
    let leaving = count(&[])?;
    let local = count(&["--not", "--remotes"])?;
    Ok(json!({ "leaving": leaving, "pushed": leaving.saturating_sub(local) }))
}

/// Moves the branch checked out to `hash`.
pub fn reset(git: &Git, root: &Path, hash: &str, mode: Reset) -> Result<()> {
    parents(git, root, hash)?;
    check_idle(git, root)?;
    let how = match mode {
        Reset::Soft => "--soft",
        Reset::Mixed => "--mixed",
        Reset::Hard => "--hard",
    };
    git.run(root, &["reset", "-q", how, hash], None).map(|_| ())
}

/// Checks out `hash` itself, on no branch.
pub fn checkout(git: &Git, root: &Path, hash: &str) -> Result<()> {
    parents(git, root, hash)?;
    git.run(root, &["switch", "-q", "--detach", hash], None)
        .map(|_| ())
}

#[cfg(test)]
#[path = "commits_test.rs"]
pub(crate) mod tests;
