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
pub(crate) fn run_at(
    git: &Git,
    root: &Path,
    remote: &str,
    args: &[&str],
    auth: &Auth,
) -> Result<String> {
    run_with_url(git, root, url_of(git, root, remote).as_deref(), args, auth)
}

/// Like [`run_at`], for a remote at `url`.
fn run_with_url(
    git: &Git,
    root: &Path,
    url: Option<&str>,
    args: &[&str],
    auth: &Auth,
) -> Result<String> {
    let credential = url.and_then(|url| auth.for_url(url));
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

/// What a new copy of a repository is made from.
#[derive(Debug, serde::Deserialize)]
pub struct CloneOptions {
    pub url: String,
    /// The branch or tag to check out; the repository's own choice when empty.
    #[serde(default)]
    pub branch: String,
    /// Only the last commit of each branch.
    #[serde(default)]
    pub shallow: bool,
    #[serde(default)]
    pub submodules: bool,
}

/// Clones a repository into the empty folder `directory`. A connection that gives next to
/// nothing for a minute is given up.
pub fn clone(git: &Git, directory: &Path, options: &CloneOptions, auth: &Auth) -> Result<()> {
    let url = options.url.trim();
    if url.is_empty() || url.starts_with('-') || url.chars().any(char::is_control) {
        return Err(Error::new("git.url-invalid"));
    }
    let mut args = vec![
        "-c",
        "http.lowSpeedLimit=100",
        "-c",
        "http.lowSpeedTime=60",
        "clone",
    ];
    let branch = format!("--branch={}", options.branch.trim());
    if !options.branch.trim().is_empty() {
        args.push(&branch);
    }
    if options.shallow {
        args.extend(["--depth=1", "--no-single-branch"]);
    }
    if options.submodules {
        args.push("--recurse-submodules");
    }
    args.extend(["--", url, "."]);
    run_with_url(git, directory, Some(url), &args, auth).map(|_| ())
}

/// The remote tags go to: the branch's when one is checked out, else `origin` or the only one.
pub(crate) fn tag_remote(git: &Git, root: &Path) -> Result<String> {
    let branch = current_branch(git, root).unwrap_or_default();
    push_remote(git, root, &branch)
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

/// Where a push of the branch checked out goes.
struct Target {
    remote: String,
    /// The branch there, in full (`refs/heads/main`).
    reference: String,
    /// Whether the branch follows it already.
    tracked: bool,
}

impl Target {
    fn name(&self) -> &str {
        self.reference
            .strip_prefix("refs/heads/")
            .unwrap_or(&self.reference)
    }
}

fn target(git: &Git, root: &Path) -> Result<Target> {
    let branch = current_branch(git, root)?;
    let remote = push_remote(git, root, &branch)?;
    let tracked = upstream(git, root, &branch).filter(|(from, _)| from == &remote);
    Ok(Target {
        remote,
        tracked: tracked.is_some(),
        reference: tracked.map_or_else(|| format!("refs/heads/{branch}"), |(_, merge)| merge),
    })
}

/// The most commits a preview of a push lists.
const MOST_LISTED: usize = 200;

fn count(git: &Git, root: &Path, args: &[&str]) -> Result<usize> {
    let mut all = vec!["rev-list", "--count"];
    all.extend_from_slice(args);
    let out = git.text(root, &all, None)?;
    Ok(out.trim().parse().unwrap_or(0))
}

/// What a push would do, as far as the last fetch knows: `{remote, branch, isNew, total,
/// commits: [{hash, author, time, subject}], behind}`; `behind` counts the remote branch's
/// commits the local one lacks, which only a forced push would get past (and drop).
pub fn outgoing(git: &Git, root: &Path) -> Result<Value> {
    let target = target(git, root)?;
    let there = format!("refs/remotes/{}/{}", target.remote, target.name());
    let known = git
        .run(root, &["rev-parse", "--verify", "-q", &there], None)
        .is_ok();
    // A new branch brings what no branch of the remote has.
    let without = if known {
        format!("^{there}")
    } else {
        format!("--remotes={}", target.remote)
    };
    let range = if known {
        vec!["HEAD", without.as_str()]
    } else {
        vec!["HEAD", "--not", without.as_str()]
    };
    let most = format!("--max-count={MOST_LISTED}");
    let mut args = vec!["log", "--format=%H%x1f%an%x1f%at%x1f%s", &most];
    args.extend_from_slice(&range);
    let out = git.text(root, &args, None)?;
    let commits: Vec<Value> = out
        .lines()
        .filter_map(|line| {
            let mut fields = line.splitn(4, '\u{1f}');
            let (hash, author, time) = (fields.next()?, fields.next()?, fields.next()?);
            Some(json!({
                "hash": hash,
                "author": author,
                "time": time.parse::<i64>().unwrap_or(0),
                "subject": fields.next()?,
            }))
        })
        .collect();
    let behind = if known {
        count(git, root, &[&there, "^HEAD"])?
    } else {
        0
    };
    Ok(json!({
        "remote": target.remote,
        "branch": target.name(),
        "isNew": !known,
        "total": count(git, root, &range)?,
        "commits": commits,
        "behind": behind,
    }))
}

/// Pushes the branch checked out to its upstream, or to the push remote under its own name,
/// made its upstream; `force` overwrites the remote's branch if it is still where it was last
/// fetched. `{remote, branch}`.
pub fn push(git: &Git, root: &Path, force: bool, auth: &Auth) -> Result<Value> {
    let target = target(git, root)?;
    let refspec = format!("HEAD:{}", target.reference);
    let mut args = vec!["push", "--porcelain"];
    if !target.tracked {
        args.push("--set-upstream");
    }
    if force {
        args.push("--force-with-lease");
    }
    args.extend([target.remote.as_str(), refspec.as_str()]);
    run_at(git, root, &target.remote, &args, auth)?;
    Ok(json!({ "remote": target.remote, "branch": target.name() }))
}

#[cfg(test)]
#[path = "remotes_test.rs"]
mod tests;
