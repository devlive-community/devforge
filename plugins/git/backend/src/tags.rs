//! Tags: made on a commit, deleted, and pushed to the remote. Beside a commit, the log names
//! those on it.

use std::path::Path;

use devforge_base::{Error, Result};
use serde_json::{Value, json};

use crate::git::Git;
use crate::remotes::{self, Auth};

fn reference(name: &str) -> String {
    format!("refs/tags/{name}")
}

fn exists(git: &Git, root: &Path, name: &str) -> bool {
    let reference = reference(name);
    git.run(root, &["show-ref", "--verify", "-q", &reference], None)
        .is_ok()
}

/// Fails with `git.tag-unknown` unless `name` is one of the repository's tags.
fn check_known(git: &Git, root: &Path, name: &str) -> Result<()> {
    if exists(git, root, name) {
        Ok(())
    } else {
        Err(Error::new("git.tag-unknown").with("name", name))
    }
}

/// Tags `commit` as `name`, with `message` when there is one.
pub fn create(git: &Git, root: &Path, name: &str, commit: &str, message: &str) -> Result<()> {
    crate::commits::parents(git, root, commit)?;
    let invalid = || Error::new("git.tag-invalid").with("name", name);
    if name.trim().is_empty() || name.starts_with('-') {
        return Err(invalid());
    }
    git.run(root, &["check-ref-format", &reference(name)], None)
        .map_err(|_| invalid())?;
    if exists(git, root, name) {
        return Err(Error::new("git.tag-exists").with("name", name));
    }
    if message.trim().is_empty() {
        // Even where the user's settings would have git ask for a message.
        let plain = ["tag", "--no-sign", name, commit];
        git.run(root, &plain, None)?;
    } else {
        let args = ["tag", "-a", "-F", "-", name, commit];
        git.run(root, &args, Some(message.as_bytes()))?;
    }
    Ok(())
}

/// Deletes the tag `name` here; a remote that has it keeps it.
pub fn delete(git: &Git, root: &Path, name: &str) -> Result<()> {
    check_known(git, root, name)?;
    git.run(root, &["tag", "-d", name], None).map(|_| ())
}

/// Pushes the tag `name`: `{remote}`.
pub fn push(git: &Git, root: &Path, name: &str, auth: &Auth) -> Result<Value> {
    check_known(git, root, name)?;
    let remote = remotes::tag_remote(git, root)?;
    let reference = reference(name);
    let args = ["push", "--porcelain", &remote, &reference];
    remotes::run_at(git, root, &remote, &args, auth)?;
    Ok(json!({ "remote": remote }))
}

#[cfg(test)]
#[path = "tags_test.rs"]
mod tests;
