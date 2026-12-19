//! The git command of this machine, for what the plugin needs of a repository: its remotes,
//! the branch checked out and the revision to link, and a pull request's commits checked out
//! as a branch. Git never asks the user anything here (no terminal prompt).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use devforge_base::{Error, Result};
use devforge_process_sdk::askpass;

/// Where installers put git when it is not on the `PATH` an app started from the desktop has.
const PLACES: &[&str] = if cfg!(windows) {
    &[
        r"C:\Program Files\Git\cmd\git.exe",
        r"C:\Program Files (x86)\Git\cmd\git.exe",
    ]
} else {
    &[
        "/opt/homebrew/bin/git",
        "/usr/local/bin/git",
        "/usr/bin/git",
    ]
};

/// The git command.
#[derive(Debug, Clone)]
pub struct Git {
    program: PathBuf,
}

impl Git {
    /// The git on this machine; `vcs-hosting.git-missing` when there is none.
    pub fn located() -> Result<Self> {
        let name = if cfg!(windows) { "git.exe" } else { "git" };
        std::env::var_os("PATH")
            .iter()
            .flat_map(std::env::split_paths)
            .map(|dir| dir.join(name))
            .chain(PLACES.iter().map(PathBuf::from))
            .find(|candidate| candidate.is_file())
            .map(|program| Self { program })
            .ok_or_else(|| Error::new("vcs-hosting.git-missing"))
    }

    fn command(&self, root: &Path, args: &[&str]) -> Command {
        let mut command = Command::new(&self.program);
        command
            .current_dir(root)
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "never")
            .stdin(Stdio::null());
        command
    }

    /// Runs git with `args` in `root`; what it printed, trimmed, else `vcs-hosting.git-failed`
    /// with what it said.
    pub fn run(&self, root: &Path, args: &[&str]) -> Result<String> {
        self.run_as(root, args, None)
    }

    /// Like [`Git::run`], answering git's questions for a user name and password with
    /// `credential` (`(username, password)`), when there is one.
    pub fn run_as(
        &self,
        root: &Path,
        args: &[&str],
        credential: Option<&(String, String)>,
    ) -> Result<String> {
        let answering =
            credential.and_then(|(username, password)| askpass::env(username, password));
        let mut command = match &answering {
            Some(env) => {
                let mut all: Vec<&str> = askpass::ARGS.to_vec();
                all.extend_from_slice(args);
                let mut command = self.command(root, &all);
                command.envs(env.iter().map(|(name, value)| (name, value)));
                command
            }
            None => self.command(root, args),
        };
        let output = command
            .output()
            .map_err(|e| Error::new("vcs-hosting.git-failed").with("reason", e.to_string()))?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
        } else {
            let said = String::from_utf8_lossy(&output.stderr).trim().to_string();
            Err(Error::new("vcs-hosting.git-failed").with("reason", said))
        }
    }

    /// Whether git with `args` succeeds.
    fn succeeds(&self, root: &Path, args: &[&str]) -> bool {
        self.command(root, args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    }

    /// The remotes of `root` and the address each fetches from, `origin` first.
    pub fn remotes(&self, root: &Path) -> Result<Vec<(String, String)>> {
        let listed = self.run(root, &["remote", "-v"])?;
        let mut remotes: Vec<(String, String)> = Vec::new();
        for line in listed.lines() {
            let mut parts = line.split_whitespace();
            let (Some(name), Some(url), Some("(fetch)")) =
                (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            if !remotes.iter().any(|(n, _)| n == name) {
                remotes.push((name.to_string(), url.to_string()));
            }
        }
        remotes.sort_by_key(|(name, _)| match name.as_str() {
            "origin" => 0,
            "upstream" => 1,
            _ => 2,
        });
        Ok(remotes)
    }

    /// The branch checked out; `None` when the head is detached.
    pub fn branch(&self, root: &Path) -> Option<String> {
        self.run(root, &["symbolic-ref", "--quiet", "--short", "HEAD"])
            .ok()
    }

    /// The revision a link to a file should name: the branch when it has a branch on a remote
    /// to follow, else the commit checked out.
    pub fn revision(&self, root: &Path) -> Result<String> {
        if let Some(branch) = self.branch(root)
            && self.succeeds(root, &["rev-parse", "--verify", "--quiet", "@{upstream}"])
        {
            return Ok(branch);
        }
        self.run(root, &["rev-parse", "HEAD"])
    }

    /// Fetches `reference` from `remote` and checks it out as `branch`: made when missing,
    /// moved forward when it is behind. A `branch` with commits of its own is left alone
    /// (`vcs-hosting.branch-diverged`).
    /// Fetches with `credential` when the remote needs one (see [`Git::run_as`]).
    pub fn checkout(
        &self,
        root: &Path,
        remote: &str,
        reference: &str,
        branch: &str,
        credential: Option<&(String, String)>,
    ) -> Result<()> {
        self.run_as(root, &["fetch", "--no-tags", remote, reference], credential)?;
        let fetched = self.run(root, &["rev-parse", "FETCH_HEAD"])?;
        let local = format!("refs/heads/{branch}");
        let exists = self.succeeds(root, &["rev-parse", "--verify", "--quiet", &local]);
        if exists && !self.succeeds(root, &["merge-base", "--is-ancestor", &local, &fetched]) {
            return Err(Error::new("vcs-hosting.branch-diverged").with("branch", branch));
        }
        if self.branch(root).as_deref() == Some(branch) {
            self.run(root, &["merge", "--ff-only", &fetched])?;
        } else {
            self.run(root, &["checkout", "-B", branch, &fetched])?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "git_test.rs"]
mod tests;
