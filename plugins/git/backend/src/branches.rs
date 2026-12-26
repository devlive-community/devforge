//! A repository's branches: listed, checked out, made and deleted through git.

use std::path::Path;

use devforge_base::{Error, Result};
use serde::Serialize;
use serde_json::{Value, json};

use crate::git::Git;

/// A branch.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Branch {
    /// `main`, or `origin/main` for a remote one.
    pub name: String,
    pub remote: bool,
    /// The branch it follows, for a local one.
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    /// Its commit, short.
    pub commit: String,
    /// Whether it is checked out.
    pub current: bool,
}

const FORMAT: &str = "--format=%(refname)%00%(upstream:short)%00%(upstream:track,nobracket)%00%(objectname:short)%00%(HEAD)";

/// `ahead 2, behind 1` (as `upstream:track,nobracket` says it) as numbers.
pub fn track(text: &str) -> (u32, u32) {
    let mut counts = (0, 0);
    for part in text.split(',') {
        let mut words = part.split_whitespace();
        match (words.next(), words.next().and_then(|n| n.parse().ok())) {
            (Some("ahead"), Some(n)) => counts.0 = n,
            (Some("behind"), Some(n)) => counts.1 = n,
            _ => {}
        }
    }
    counts
}

/// Reads `git for-each-ref` with [`FORMAT`].
pub fn parse(output: &str) -> Vec<Branch> {
    output
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split('\0').collect();
            if fields.len() < 5 {
                return None;
            }
            let (name, remote) = if let Some(name) = fields[0].strip_prefix("refs/heads/") {
                (name, false)
            } else {
                (fields[0].strip_prefix("refs/remotes/")?, true)
            };
            // `origin/HEAD` points at a branch listed anyway.
            if remote && name.ends_with("/HEAD") {
                return None;
            }
            let (ahead, behind) = track(fields[2]);
            Some(Branch {
                name: name.to_string(),
                remote,
                upstream: (!fields[1].is_empty()).then(|| fields[1].to_string()),
                ahead,
                behind,
                commit: fields[3].to_string(),
                current: fields[4] == "*",
            })
        })
        .collect()
}

/// The branches of the repository at `root`, local ones first.
pub fn all(git: &Git, root: &Path) -> Result<Vec<Branch>> {
    let refs = ["for-each-ref", FORMAT, "refs/heads", "refs/remotes"];
    Ok(parse(&git.text(root, &refs, None)?))
}

/// The branches of the repository at `root`, and the one checked out.
pub fn list(git: &Git, root: &Path) -> Result<Value> {
    let branches = all(git, root)?;
    let current = branches.iter().find(|b| b.current).map(|b| b.name.clone());
    Ok(json!({ "current": current, "branches": branches }))
}

/// Fails with `git.branch-invalid` unless git takes `name` as a new branch's name.
pub fn check_name(git: &Git, root: &Path, name: &str) -> Result<()> {
    if name.trim().is_empty() || name.starts_with('-') {
        return Err(Error::new("git.branch-invalid").with("name", name));
    }
    git.run(root, &["check-ref-format", "--branch", name], None)
        .map(|_| ())
        .map_err(|_| Error::new("git.branch-invalid").with("name", name))
}

/// Checks out `name`: a local branch, or a remote one through a local branch following it
/// (the one of the same name when there is one).
pub fn checkout(git: &Git, root: &Path, name: &str) -> Result<()> {
    let branches = all(git, root)?;
    let branch = branches
        .iter()
        .find(|b| b.name == name)
        .ok_or_else(|| Error::new("git.branch-unknown").with("name", name))?;
    if !branch.remote {
        git.run(root, &["switch", "--no-guess", "--", name], None)?;
        return Ok(());
    }
    let local = name.split_once('/').map_or(name, |(_, rest)| rest);
    if branches.iter().any(|b| !b.remote && b.name == local) {
        git.run(root, &["switch", "--no-guess", "--", local], None)?;
    } else {
        git.run(root, &["switch", "--track", name], None)?;
    }
    Ok(())
}

/// Makes branch `name` at `start` (the commit checked out when `None`), and checks it out
/// when `switch`.
pub fn create(git: &Git, root: &Path, name: &str, start: Option<&str>, switch: bool) -> Result<()> {
    check_name(git, root, name)?;
    if start.is_some_and(|s| s.starts_with('-')) {
        return Err(Error::new("git.branch-invalid").with("name", name));
    }
    let mut args = if switch {
        vec!["switch", "-c", name]
    } else {
        vec!["branch", name]
    };
    args.extend(start);
    git.run(root, &args, None).map(|_| ())
}

/// Deletes the local branch `name`. One with commits that neither the checked out branch nor
/// its own upstream has fails with `git.branch-not-merged` unless `force`.
pub fn delete(git: &Git, root: &Path, name: &str, force: bool) -> Result<()> {
    let out = git.text(root, &["for-each-ref", FORMAT, "refs/heads"], None)?;
    let branch = parse(&out)
        .into_iter()
        .find(|b| b.name == name)
        .ok_or_else(|| Error::new("git.branch-unknown").with("name", name))?;
    if branch.current {
        return Err(Error::new("git.branch-current").with("name", name));
    }
    let reference = format!("refs/heads/{name}");
    if !force {
        let merged = |into: &str| {
            git.run(
                root,
                &["merge-base", "--is-ancestor", &reference, into],
                None,
            )
            .is_ok()
        };
        let upstream_has = branch.upstream.as_deref().is_some_and(merged);
        if !merged("HEAD") && !upstream_has {
            return Err(Error::new("git.branch-not-merged").with("name", name));
        }
    }
    git.run(root, &["branch", "-D", "--", name], None)
        .map(|_| ())
}

#[cfg(test)]
#[path = "branches_test.rs"]
mod tests;
