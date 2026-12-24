//! An interactive rebase: the commits from one to the branch's last, replayed in another order,
//! with other messages, joined, or left out.
//!
//! [`plan`] lists them; [`run`] takes what to do with each and has git replay them from a list
//! made here. New messages are given by commands in that list, so they are still given when the
//! rebase stops on conflicts and goes on later (see [`crate::conflicts::proceed`]).

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use devforge_base::{Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::commits;
use crate::conflicts::{self, Operation};
use crate::git::Git;
use crate::status::Kind;

/// The most commits replayed at once.
pub const MOST: usize = 300;

/// The folder of the new messages, in the repository's own.
const MESSAGES: &str = "devforge-rebase";

/// What becomes of a commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Pick,
    /// Kept, with another message.
    Reword,
    /// Joined to the one before it, the messages too.
    Squash,
    /// Joined to the one before it, whose message stays.
    Fixup,
    Drop,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Step {
    pub hash: String,
    pub action: Action,
    /// The message, for `reword` and `squash`; the commit's own when left out.
    #[serde(default)]
    pub message: Option<String>,
}

struct Commit {
    hash: String,
    message: String,
}

/// The commits from `from` to the last one, the oldest first.
fn commits(git: &Git, root: &Path, from: &str) -> Result<Vec<Commit>> {
    let parents = commits::parents(git, root, from)?;
    let outside = || Error::new("git.rebase-not-on-branch").with("commit", from);
    git.run(root, &["merge-base", "--is-ancestor", from, "HEAD"], None)
        .map_err(|_| outside())?;
    let not = parents.first().map(|parent| format!("^{parent}"));
    let mut range = vec!["HEAD"];
    range.extend(not.as_deref());
    let merges = [&["rev-list", "--merges", "--max-count=1"], range.as_slice()].concat();
    if parents.len() > 1 || !git.text(root, &merges, None)?.trim().is_empty() {
        return Err(Error::new("git.rebase-merges"));
    }
    let listed = [
        &["log", "--reverse", "--topo-order", "--format=%H%x1f%B%x1e"],
        range.as_slice(),
    ]
    .concat();
    let found: Vec<Commit> = git
        .text(root, &listed, None)?
        .split('\u{1e}')
        .filter_map(|record| {
            let (hash, message) = record.trim_start().split_once('\u{1f}')?;
            Some(Commit {
                hash: hash.to_string(),
                message: message.trim_end().to_string(),
            })
        })
        .collect();
    if found.len() > MOST {
        return Err(Error::new("git.rebase-too-many").with("most", MOST));
    }
    Ok(found)
}

/// Fails unless nothing is under way and every change to a tracked file is committed.
fn check_ready(git: &Git, root: &Path) -> Result<()> {
    commits::check_idle(git, root)?;
    let status = crate::ops::status(git, root)?;
    if status.changes.iter().any(|c| c.kind != Kind::Untracked) {
        return Err(Error::new("git.rebase-uncommitted"));
    }
    Ok(())
}

/// The commits a rebase from `from` replays: `{commits: [{hash, message}], pushed}`, the oldest
/// first; `pushed` is how many a remote has already, as far as the last fetch knows.
pub fn plan(git: &Git, root: &Path, from: &str) -> Result<Value> {
    let found = commits(git, root, from)?;
    check_ready(git, root)?;
    let pushed = commits::leaving(git, root, from)?["pushed"]
        .as_u64()
        .unwrap_or(0);
    // What `leaving` counts begins after `from` itself.
    let remote = git.text(root, &["branch", "-r", "--contains", from], None)?;
    let pushed = pushed + u64::from(!remote.trim().is_empty());
    let commits: Vec<Value> = found
        .iter()
        .map(|c| json!({ "hash": c.hash, "message": c.message }))
        .collect();
    Ok(json!({ "commits": commits, "pushed": pushed }))
}

/// `text` as one word of a shell command.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

fn slashes(path: &Path) -> String {
    let text = path.display().to_string();
    if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text
    }
}

/// How a replayed commit is told: by when it was written and its message.
const TOLD: &str = "git log -1 --format='%at %B'";

/// Replays the commits from `from` on as `steps` say, in their order: `{conflicts}`, true when
/// it stopped on conflicts to resolve.
pub fn run(git: &Git, root: &Path, from: &str, steps: &[Step]) -> Result<Value> {
    let found = commits(git, root, from)?;
    check_ready(git, root)?;
    let mut known: Vec<&str> = found.iter().map(|c| c.hash.as_str()).collect();
    let mut given: Vec<&str> = steps.iter().map(|s| s.hash.as_str()).collect();
    known.sort_unstable();
    given.sort_unstable();
    if known != given {
        return Err(Error::new("git.rebase-stale"));
    }
    let kept: Vec<&Step> = steps.iter().filter(|s| s.action != Action::Drop).collect();
    match kept.first() {
        None => return Err(Error::new("git.rebase-nothing")),
        Some(first) if matches!(first.action, Action::Squash | Action::Fixup) => {
            return Err(Error::new("git.rebase-first"));
        }
        _ => {}
    }

    let dir = conflicts::git_dir(git, root)?.join(MESSAGES);
    let io = |path: &Path, e: &std::io::Error| {
        Error::new("git.io")
            .with("path", path.display().to_string())
            .with("reason", e.to_string())
    };
    if dir.exists() {
        // Those of an earlier rebase, over by now.
        fs::remove_dir_all(&dir).map_err(|e| io(&dir, &e))?;
    }
    fs::create_dir_all(&dir).map_err(|e| io(&dir, &e))?;

    let original = |hash: &str| {
        let commit = found.iter().find(|c| c.hash == hash);
        commit.map(|c| c.message.clone()).unwrap_or_default()
    };
    let mut todo = String::new();
    let mut rest = kept.as_slice();
    let mut number = 0;
    while let Some((lead, after)) = rest.split_first() {
        let joined = after
            .iter()
            .take_while(|s| matches!(s.action, Action::Squash | Action::Fixup))
            .count();
        let (group, next) = after.split_at(joined);
        rest = next;
        let _ = writeln!(todo, "pick {}", lead.hash);
        for step in group {
            let _ = writeln!(todo, "fixup {}", step.hash);
        }
        let mut messages = Vec::new();
        let mut changed = false;
        for step in std::iter::once(lead).chain(group) {
            if step.action == Action::Fixup {
                continue;
            }
            changed |= step.action != Action::Pick;
            let own = || original(&step.hash);
            let message = match step.action {
                Action::Pick => own(),
                _ => step.message.clone().unwrap_or_else(own),
            };
            if !message.trim().is_empty() {
                messages.push(message.trim().to_string());
            }
        }
        if !changed {
            continue;
        }
        if messages.is_empty() {
            return Err(Error::new("git.no-message"));
        }
        number += 1;
        let file = dir.join(number.to_string());
        fs::write(&file, messages.join("\n\n") + "\n").map_err(|e| io(&file, &e))?;
        let told = git.run(root, &["log", "-1", "--format=%at %B", &lead.hash], None)?;
        let told = git.text(root, &["hash-object", "--stdin"], Some(&told))?;
        // Resolving its conflicts may have left nothing of the commit: git then leaves it out,
        // and the one before must keep its message.
        let _ = writeln!(
            todo,
            "exec test \"$({TOLD} | git hash-object --stdin)\" != {} || git commit -q --amend --no-verify --allow-empty -F {}",
            told.trim(),
            quoted(&slashes(&file)),
        );
    }
    let list = dir.join("todo");
    fs::write(&list, todo).map_err(|e| io(&list, &e))?;

    let editor = format!("cp {}", quoted(&slashes(&list)));
    let base = commits::parents(git, root, from)?.into_iter().next();
    let mut args = vec![
        "-c",
        "rebase.autoSquash=false",
        "-c",
        "rebase.updateRefs=false",
        "-c",
        "rebase.missingCommitsCheck=ignore",
        "rebase",
        "-i",
        "--empty=keep",
        "--no-autostash",
    ];
    args.push(base.as_deref().unwrap_or("--root"));
    let env = [
        ("GIT_SEQUENCE_EDITOR", editor.as_str()),
        ("GIT_EDITOR", ":"),
    ];
    let done = git.run_with(root, &args, None, &env);
    if conflicts::operation(git, root)? == Some(Operation::Rebase) {
        if commits::conflicted(git, root)? {
            return Ok(json!({ "conflicts": true }));
        }
        // Stopped by something else: the commit window shows it under way.
        done?;
        return Ok(json!({ "conflicts": false }));
    }
    // What is left behind is taken away before the next rebase.
    let _ = fs::remove_dir_all(&dir);
    done.map(|_| json!({ "conflicts": false }))
}

#[cfg(test)]
#[path = "rebase_test.rs"]
mod tests;
