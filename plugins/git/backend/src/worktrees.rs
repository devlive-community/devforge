//! A repository's working trees: more folders of one repository, each with a branch of its own
//! checked out, listed, made and removed through git.

use std::path::{Path, PathBuf};

use devforge_base::path::{canonical, plain};
use devforge_base::{Error, Result};
use serde::Serialize;
use serde_json::{Value, json};

use crate::branches;
use crate::git::Git;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Worktree {
    pub path: PathBuf,
    /// The branch checked out; nothing when a commit is.
    pub branch: Option<String>,
    /// Its commit, short.
    pub commit: String,
    /// The one that was asked in.
    pub current: bool,
    /// The one the repository itself lies in, which cannot be removed.
    pub main: bool,
    /// Kept from being removed (`git worktree lock`).
    pub locked: bool,
    /// Its folder is gone.
    pub missing: bool,
}

/// Reads `git worktree list --porcelain`; the first is the main one.
pub fn parse(output: &str) -> Vec<Worktree> {
    let mut found: Vec<Worktree> = Vec::new();
    let mut bare = false;
    for line in output.lines() {
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        if word == "worktree" {
            found.push(Worktree {
                path: PathBuf::from(rest),
                main: found.is_empty(),
                ..Worktree::default()
            });
            continue;
        }
        let Some(tree) = found.last_mut() else {
            continue;
        };
        match word {
            "HEAD" => tree.commit = rest.chars().take(8).collect(),
            "branch" => {
                let name = rest.strip_prefix("refs/heads/").unwrap_or(rest);
                tree.branch = Some(name.to_string());
            }
            "locked" => tree.locked = true,
            "prunable" => tree.missing = true,
            // The repository has no files of its own there.
            "bare" => bare = true,
            _ => {}
        }
    }
    if bare {
        found.remove(0);
    }
    found
}

/// Whether both lead to the same folder, however they are written.
fn same(a: &Path, b: &Path) -> bool {
    let real = |path: &Path| canonical(path).unwrap_or_else(|_| plain(path));
    a == b || real(a) == real(b)
}

pub fn all(git: &Git, root: &Path) -> Result<Vec<Worktree>> {
    let out = git.text(root, &["worktree", "list", "--porcelain"], None)?;
    let mut trees = parse(&out);
    for tree in &mut trees {
        tree.current = same(&tree.path, root);
        tree.missing |= !tree.path.is_dir();
    }
    Ok(trees)
}

/// The working trees of the repository at `root`, and the folder new ones are offered in:
/// beside the main one, called like it.
pub fn list(git: &Git, root: &Path) -> Result<Value> {
    let trees = all(git, root)?;
    let main = trees.first().map_or(root, |tree| tree.path.as_path());
    Ok(json!({ "worktrees": trees, "base": main }))
}

/// Which branch a new working tree has checked out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wanted<'a> {
    /// A new branch, from what is checked out at the root.
    New(&'a str),
    /// One there is: a local branch, or a remote one through a local branch following it.
    Existing(&'a str),
}

/// Makes a working tree at `path`, whose folder must not exist or be empty.
pub fn add(git: &Git, root: &Path, path: &Path, wanted: &Wanted<'_>) -> Result<Value> {
    // Git makes no folder at a verbatim path of Windows.
    let path = plain(path);
    let path = path.as_path();
    let shown = path.to_string_lossy().into_owned();
    let invalid = || Error::new("git.worktree-path").with("path", shown.as_str());
    if !path.is_absolute() {
        return Err(invalid());
    }
    let taken = std::fs::read_dir(path).map_or(path.exists(), |mut inside| inside.next().is_some());
    if taken {
        return Err(Error::new("git.worktree-taken").with("path", shown.as_str()));
    }
    let mut args = vec!["worktree", "add"];
    match wanted {
        Wanted::New(name) => {
            branches::check_name(git, root, name)?;
            args.extend(["-b", name, "--", &shown]);
        }
        Wanted::Existing(name) => {
            let known = branches::all(git, root)?;
            let branch = known.iter().find(|branch| branch.name == *name);
            let branch =
                branch.ok_or_else(|| Error::new("git.branch-unknown").with("name", *name))?;
            let local = match name.split_once('/') {
                Some((_, rest)) if branch.remote => rest,
                _ => *name,
            };
            let holder = all(git, root)?
                .into_iter()
                .find(|tree| tree.branch.as_deref() == Some(local));
            if let Some(holder) = holder {
                return Err(Error::new("git.worktree-branch")
                    .with("name", local)
                    .with("path", holder.path.display().to_string()));
            }
            if known
                .iter()
                .any(|branch| !branch.remote && branch.name == local)
            {
                args.extend(["--", &shown, local]);
            } else {
                args.extend(["--track", "-b", local, "--", &shown, name]);
            }
        }
    }
    git.run(root, &args, None)?;
    Ok(json!({ "path": path }))
}

/// Removes the working tree at `path` with its folder; its branch stays. One with changes that
/// are not committed, or files git does not know, fails with `git.worktree-changed` unless
/// `force`.
pub fn remove(git: &Git, root: &Path, path: &Path, force: bool) -> Result<()> {
    let shown = path.display().to_string();
    let error = |code: &'static str| Error::new(code).with("path", shown.as_str());
    let trees = all(git, root)?;
    let tree = trees.iter().find(|tree| same(&tree.path, path));
    let tree = tree.ok_or_else(|| error("git.worktree-unknown"))?;
    if tree.main || tree.current {
        return Err(error("git.worktree-current"));
    }
    if tree.locked {
        return Err(error("git.worktree-locked"));
    }
    if !tree.missing && !force {
        let args = ["status", "--porcelain", "--untracked-files=normal"];
        if !git.text(path, &args, None)?.trim().is_empty() {
            return Err(error("git.worktree-changed"));
        }
    }
    let mut args = vec!["worktree", "remove"];
    if force || tree.missing {
        args.push("--force");
    }
    let given = path.to_string_lossy();
    args.extend(["--", &given]);
    git.run(root, &args, None).map(|_| ())
}

#[cfg(test)]
#[path = "worktrees_test.rs"]
mod tests;
