//! The Git plugin's code: the project's Git repositories for its commit tool window
//! (`ui/commit/index.js`), through the git command of this machine (see [`git`]).
//!
//! The window calls (`pluginBackend/call`, with the window's project):
//!
//! - `view` → `{repositories: [{root, name, branch, changes: [..]}]}`: each repository of the
//!   project (see [`repos`]) with its branch and changed files (see [`status`],
//!   [`ops::change_view`]);
//! - `compare` (`{root, path}`) → the file in the last commit and now (see [`ops::compare`]);
//! - `commit` (`{root, message, paths, amend}`) → commits the chosen files as they are now
//!   (see [`ops::commit`]);
//! - `lastMessage` (`{root}`) → the last commit's message, to amend it;
//! - `rollback` (`{root, paths}`) → takes the chosen changes back (see [`ops::rollback`]).
//!
//! A root must be one of the project's repositories. Writes to a repository run one at a time;
//! after one, the window hears [`CHANGED`] (`{root}`).

pub mod git;
pub mod ops;
pub mod repos;
pub mod status;

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Host, Plugin, Serial, UiCaller};
use serde_json::{Value, json};

use crate::git::Git;

/// The topic the window hears on when a repository changed through it: `{root}`.
pub const CHANGED: &str = "changed";

/// The Git plugin as the IDE runs it; calls run at the same time.
#[derive(Debug, Default)]
pub struct GitPlugin {
    /// The git to run; this machine's unless a test says otherwise.
    program: Option<PathBuf>,
    /// Writes to a repository, one at a time.
    writing: Serial<PathBuf>,
}

#[derive(Debug, serde::Deserialize)]
struct RootArgs {
    root: PathBuf,
}

#[derive(Debug, serde::Deserialize)]
struct PathArgs {
    root: PathBuf,
    path: String,
}

#[derive(Debug, serde::Deserialize)]
struct PathsArgs {
    root: PathBuf,
    paths: Vec<String>,
}

#[derive(Debug, serde::Deserialize)]
struct CommitArgs {
    root: PathBuf,
    #[serde(flatten)]
    commit: ops::CommitArgs,
}

fn parse<T: serde::de::DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|error| Error::new("plugin.params.invalid").with("reason", error.to_string()))
}

fn name_of(root: &Path) -> String {
    root.file_name().map_or_else(
        || root.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

impl GitPlugin {
    pub fn new() -> Self {
        Self::default()
    }

    /// The plugin running `program` as git.
    pub fn with_git(program: PathBuf) -> Self {
        Self {
            program: Some(program),
            ..Self::default()
        }
    }

    fn git(&self) -> Result<Git> {
        match &self.program {
            Some(program) => Ok(Git::new(program.clone())),
            None => Git::located(),
        }
    }

    /// `root` if it is one of `project`'s repositories; `git.repository-unknown` otherwise.
    fn repository(project: &Path, root: &Path) -> Result<PathBuf> {
        repos::repositories(project)
            .into_iter()
            .find(|known| known == root)
            .ok_or_else(|| {
                Error::new("git.repository-unknown").with("root", root.display().to_string())
            })
    }

    /// What the window shows of `project`.
    pub fn view(&self, project: &Path) -> Result<Value> {
        let roots = repos::repositories(project);
        if roots.is_empty() {
            return Ok(json!({ "repositories": [] }));
        }
        let git = self.git()?;
        let mut repositories = Vec::with_capacity(roots.len());
        for root in roots {
            let status = ops::status(&git, &root)?;
            let changes: Vec<Value> = status
                .changes
                .iter()
                .map(|change| ops::change_view(&root, change))
                .collect();
            repositories.push(json!({
                "root": root,
                "name": name_of(&root),
                "branch": status.branch,
                "changes": changes,
            }));
        }
        Ok(json!({ "repositories": repositories }))
    }

    /// Runs `write` on the repository `root` of `project`, one at a time, then tells the window.
    fn write(
        &self,
        host: &Host,
        project: &Path,
        root: &Path,
        write: impl FnOnce(&Git, &Path) -> Result<Value>,
    ) -> Result<Value> {
        let root = Self::repository(project, root)?;
        let git = self.git()?;
        let done = self.writing.run(root.clone(), || write(&git, &root));
        let data = json!({ "root": root });
        if let Err(error) = host.emit(None, CHANGED, data) {
            eprintln!("git: the commit window was not told of a change: {error}");
        }
        done
    }

    /// Answers a call of the window of `project`.
    pub fn handle(
        &self,
        host: &Host,
        project: &Path,
        method: &str,
        params: Value,
    ) -> Result<Value> {
        match method {
            "view" => self.view(project),
            "compare" => {
                let PathArgs { root, path } = parse(params)?;
                let root = Self::repository(project, &root)?;
                ops::compare(&self.git()?, &root, &path)
            }
            "lastMessage" => {
                let RootArgs { root } = parse(params)?;
                let root = Self::repository(project, &root)?;
                ops::last_message(&self.git()?, &root).map(Value::String)
            }
            "commit" => {
                let CommitArgs { root, commit } = parse(params)?;
                let scratch = std::env::var_os("DEVFORGE_PLUGIN_DATA")
                    .filter(|value| !value.is_empty())
                    .map_or_else(std::env::temp_dir, PathBuf::from)
                    .join("messages");
                self.write(host, project, &root, |git, root| {
                    ops::commit(git, root, &commit, &scratch)
                })
            }
            "rollback" => {
                let PathsArgs { root, paths } = parse(params)?;
                self.write(host, project, &root, |git, root| {
                    ops::rollback(git, root, &paths).map(|()| Value::Null)
                })
            }
            _ => Err(Error::new("plugin.ui-request.unsupported").with("method", method)),
        }
    }
}

impl Plugin for GitPlugin {
    fn ui_request(
        &self,
        host: &Cx,
        caller: &UiCaller,
        method: &str,
        params: Value,
    ) -> Result<Value> {
        let project = caller
            .project
            .clone()
            .ok_or_else(|| Error::new("git.no-project"))?;
        self.handle(host, &project, method, params)
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
