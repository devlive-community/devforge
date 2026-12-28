//! Two branches beside each other: how many commits each has alone, and what one changed since
//! it left the other.

use std::path::Path;

use devforge_base::{Error, Result};
use serde_json::{Value, json};

use crate::git::Git;
use crate::{branches, history, ops};

/// The commit `name` is at: a branch as the list has it (`main`, `origin/main`), or `HEAD`.
pub fn tip(git: &Git, root: &Path, name: &str) -> Result<String> {
    let unknown = || Error::new("git.branch-unknown").with("name", name);
    let reference = if name == "HEAD" {
        name.to_string()
    } else {
        let branch = branches::all(git, root)?
            .into_iter()
            .find(|b| b.name == name)
            .ok_or_else(unknown)?;
        let kind = if branch.remote { "remotes" } else { "heads" };
        format!("refs/{kind}/{name}")
    };
    let revision = format!("{reference}^{{commit}}");
    let hash = git
        .text(root, &["rev-parse", "--verify", "-q", &revision], None)
        .map_err(|_| unknown())?;
    Ok(hash.trim().to_string())
}

/// `branch` against `base`: `ahead` commits only `branch` has and `behind` only `base`, and the
/// `files` that differ between `from` and `to`. `from` is where the two parted, so that what
/// happened on `base` since does not show as undone; it is `base` itself when they share nothing.
pub fn compare(git: &Git, root: &Path, base: &str, branch: &str) -> Result<Value> {
    let (left, right) = (tip(git, root, base)?, tip(git, root, branch)?);
    let both = format!("{left}...{right}");
    let counts = git.text(root, &["rev-list", "--left-right", "--count", &both], None)?;
    let mut counts = counts
        .split_whitespace()
        .map(|n| n.parse::<u64>().unwrap_or(0));
    let (behind, ahead) = (counts.next().unwrap_or(0), counts.next().unwrap_or(0));
    let parted = git
        .text(root, &["merge-base", &left, &right], None)
        .ok()
        .map(|hash| hash.trim().to_string())
        .filter(|hash| !hash.is_empty());
    let from = parted.unwrap_or(left);
    let args = [
        "diff-tree",
        "-r",
        "-M",
        "-z",
        "--name-status",
        &from,
        &right,
    ];
    let files = history::parse_name_status(&git.text(root, &args, None)?);
    Ok(json!({ "from": from, "to": right, "ahead": ahead, "behind": behind, "files": files }))
}

/// The file `path` (`orig` before a rename) at the commits `from` and `to`.
pub fn sides(
    git: &Git,
    root: &Path,
    from: &str,
    to: &str,
    path: &str,
    orig: Option<&str>,
) -> Result<Value> {
    for hash in [from, to] {
        if !history::hash_like(hash) {
            return Err(Error::new("git.commit-unknown").with("commit", hash));
        }
    }
    let before = history::blob(git, root, from, orig.unwrap_or(path))?;
    let after = history::blob(git, root, to, path)?;
    Ok(json!({ "before": ops::side_of(path, before)?, "after": ops::side_of(path, after)? }))
}

#[cfg(test)]
#[path = "between_test.rs"]
mod tests;
