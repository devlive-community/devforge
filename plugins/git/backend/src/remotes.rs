//! A repository's remotes: fetching from them, updating the branch checked out with what its
//! upstream has (a pull), and pushing it.
//!
//! Git asks nothing here: https remotes are answered with the user's account for their host
//! when there is one (see [`Auth`]), else by the user's own credential helpers; ssh runs in
//! batch mode unless the user set an ssh command of their own.

use std::collections::HashMap;
use std::path::Path;

use devforge_base::{Error, Result};
use devforge_process_sdk::askpass;
use serde_json::{Value, json};

use crate::git::Git;

/// A user name and password reaching a host.
pub type Credential = (String, String);

/// Finds a host's credential.
type Lookup<'a> = Box<dyn Fn(&str) -> Option<Credential> + 'a>;

/// The credentials to answer git with, by host; asked for when first needed.
pub struct Auth<'a> {
    lookup: Lookup<'a>,
    known: std::cell::RefCell<HashMap<String, Option<Credential>>>,
}

impl std::fmt::Debug for Auth<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Auth").finish_non_exhaustive()
    }
}

impl<'a> Auth<'a> {
    /// Credentials from `lookup` (a host's, or none).
    pub fn new(lookup: impl Fn(&str) -> Option<Credential> + 'a) -> Self {
        Self {
            lookup: Box::new(lookup),
            known: std::cell::RefCell::default(),
        }
    }

    /// No credentials: git asks the user's own helpers.
    pub fn none() -> Self {
        Self::new(|_| None)
    }

    fn for_url(&self, url: &str) -> Option<Credential> {
        let host = https_host(url)?;
        self.known
            .borrow_mut()
            .entry(host.clone())
            .or_insert_with(|| (self.lookup)(&host))
            .clone()
    }
}

/// The host of an `https` (or `http`) remote address; `None` for any other.
pub fn https_host(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?;
    let host = host.split(':').next()?;
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

fn config(git: &Git, root: &Path, key: &str) -> Option<String> {
    git.text(root, &["config", "--get", key], None)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// The names of `root`'s remotes.
pub fn names(git: &Git, root: &Path) -> Result<Vec<String>> {
    Ok(git
        .text(root, &["remote"], None)?
        .lines()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect())
}

fn url_of(git: &Git, root: &Path, remote: &str) -> Option<String> {
    git.text(root, &["remote", "get-url", remote], None)
        .ok()
        .map(|url| url.trim().to_string())
}

/// Runs git with `args` against `remote`, answering it as [`Auth`] says.
fn run_at(git: &Git, root: &Path, remote: &str, args: &[&str], auth: &Auth) -> Result<String> {
    let credential = url_of(git, root, remote).and_then(|url| auth.for_url(&url));
    let answering = credential
        .as_ref()
        .and_then(|(username, password)| askpass::env(username, password));
    let mut env: Vec<(String, String)> = answering
        .unwrap_or_default()
        .into_iter()
        .map(|(name, value)| (name, value.to_string_lossy().into_owned()))
        .collect();
    if std::env::var_os("GIT_SSH_COMMAND").is_none()
        && config(git, root, "core.sshCommand").is_none()
    {
        env.push(("GIT_SSH_COMMAND".into(), "ssh -o BatchMode=yes".into()));
    }
    let mut all: Vec<&str> = Vec::new();
    if credential.is_some() {
        all.extend_from_slice(&askpass::ARGS);
    }
    all.extend_from_slice(args);
    let env: Vec<(&str, &str)> = env.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect();
    let out = git.run_with(root, &all, None, &env)?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

/// The branch checked out; `git.detached` when none is.
fn current_branch(git: &Git, root: &Path) -> Result<String> {
    git.text(root, &["symbolic-ref", "--quiet", "--short", "HEAD"], None)
        .map(|name| name.trim().to_string())
        .ok()
        .filter(|name| !name.is_empty())
        .ok_or_else(|| Error::new("git.detached"))
}

/// The remote the branch pulls from and the branch there (`refs/heads/..`), if it has one.
fn upstream(git: &Git, root: &Path, branch: &str) -> Option<(String, String)> {
    let remote = config(git, root, &format!("branch.{branch}.remote"))?;
    let merge = config(git, root, &format!("branch.{branch}.merge"))?;
    Some((remote, merge))
}

/// Fetches every remote of `root`, dropping branches gone from them: `{remotes}`.
pub fn fetch(git: &Git, root: &Path, auth: &Auth) -> Result<Value> {
    let remotes = names(git, root)?;
    for remote in &remotes {
        run_at(git, root, remote, &["fetch", "--prune", remote], auth)?;
    }
    Ok(json!({ "remotes": remotes.len() }))
}

/// Brings what the branch's upstream has into it, merging (or rebasing on it, `rebase`):
/// `{conflicts}`, true when it stopped on conflicts to resolve.
pub fn pull(git: &Git, root: &Path, rebase: bool, auth: &Auth) -> Result<Value> {
    let branch = current_branch(git, root)?;
    let (remote, merge) = upstream(git, root, &branch)
        .ok_or_else(|| Error::new("git.no-upstream").with("branch", branch.as_str()))?;
    let how = if rebase { "--rebase" } else { "--no-rebase" };
    let pulled = run_at(
        git,
        root,
        &remote,
        &["pull", "--no-edit", how, &remote, &merge],
        auth,
    );
    match pulled {
        Ok(_) => Ok(json!({ "conflicts": false })),
        // Stopped on conflicts: the commit window shows them with the operation under way.
        Err(_) if crate::conflicts::operation(git, root)?.is_some() => {
            Ok(json!({ "conflicts": true }))
        }
        Err(error) => Err(error),
    }
}

/// The remote the branch pushes to: its push remote, the repository's, the one it pulls
/// from, else `origin` (or the only remote).
fn push_remote(git: &Git, root: &Path, branch: &str) -> Result<String> {
    if let Some(remote) = config(git, root, &format!("branch.{branch}.pushRemote"))
        .or_else(|| config(git, root, "remote.pushDefault"))
        .or_else(|| config(git, root, &format!("branch.{branch}.remote")))
    {
        return Ok(remote);
    }
    let remotes = names(git, root)?;
    if remotes.iter().any(|r| r == "origin") {
        return Ok("origin".into());
    }
    match remotes.as_slice() {
        [only] => Ok(only.clone()),
        [] => Err(Error::new("git.no-remote")),
        _ => Err(Error::new("git.no-upstream").with("branch", branch)),
    }
}

/// Pushes the branch checked out to its upstream, or to the push remote under its own name,
/// made its upstream; `force` overwrites the remote's branch if it is still where it was last
/// fetched. `{remote, branch}`.
pub fn push(git: &Git, root: &Path, force: bool, auth: &Auth) -> Result<Value> {
    let branch = current_branch(git, root)?;
    let remote = push_remote(git, root, &branch)?;
    let tracked = upstream(git, root, &branch).filter(|(from, _)| from == &remote);
    let (target, set_upstream) = match &tracked {
        Some((_, merge)) => (merge.clone(), false),
        None => (format!("refs/heads/{branch}"), true),
    };
    let refspec = format!("HEAD:{target}");
    let mut args = vec!["push", "--porcelain"];
    if set_upstream {
        args.push("--set-upstream");
    }
    if force {
        args.push("--force-with-lease");
    }
    args.extend([remote.as_str(), refspec.as_str()]);
    run_at(git, root, &remote, &args, auth)?;
    let name = target.strip_prefix("refs/heads/").unwrap_or(&target);
    Ok(json!({ "remote": remote, "branch": name }))
}

#[cfg(test)]
#[path = "remotes_test.rs"]
mod tests;
