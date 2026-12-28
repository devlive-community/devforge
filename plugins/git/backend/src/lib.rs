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
//! - `review` (as `commit`) → what to show the user before that commit is made (see
//!   [`review`]); `template` (`{root}`) → the text new messages begin with;
//! - `lastMessage` (`{root}`) → the last commit's message, to amend it;
//! - `rollback` (`{root, paths}`) → takes the chosen changes back (see [`ops::rollback`]);
//! - `fetch`, `pull` and `push` (`{root, force?}`) with the repository's remotes (see
//!   [`remotes`]), answering https remotes with the user's account for the host.
//!
//! Its log window (`ui/log/index.js`) and branch widget (`ui/branch/index.js`) call:
//!
//! - `heads` → `{repositories: [{root, name, branch}]}`: the branch each one has checked out;
//! - `log` (`{root, limit, all}`) → the newest commits with their graph rows (see
//!   [`history::log`]), those a `filter` (`{text, author}`) takes; `details` (`{root, commit}`) → one commit and its files;
//!   `compareAt` (`{root, commit, path, orig?}`) → a file before and after a commit;
//! - `compareBranches` (`{root, base, branch}`) → what a branch has that another does not (see
//!   [`between::compare`]), `log` with `between` (`{base, branch}`) → those commits, and
//!   `compareBetween` (`{root, from, to, path, orig?}`) → a file at two commits;
//! - `branches` (`{root}`) → the branches (see [`branches::list`]); `checkout`
//!   (`{root, name}`), `newBranch` (`{root, name, start?, switch}`), `deleteBranch`
//!   (`{root, name, force}`);
//! - `cherryPick`, `revert` and `checkoutCommit` (`{root, commit}`), `reset`
//!   (`{root, commit, mode}`) with one commit (see [`commits`]); `leaving` (`{root, commit}`)
//!   → what such a reset takes off the branch; `outgoing` (`{root}`) → what a push would do
//!   (see [`remotes::outgoing`]);
//! - `stashes` (`{root}`), `stash` (`{root, message, paths}`), `stashAct`
//!   (`{root, commit, action}`) and `stashDetails` (`{root, commit}`): changes put aside (see
//!   [`stash`]).
//!
//! Tags (see [`tags`]): `newTag` (`{root, name, commit, message?}`), `deleteTag` and `pushTag`
//! (`{root, name}`). An interactive rebase (see [`rebase`]): `rebasePlan` (`{root, commit}`) →
//! the commits it replays, `rebase` (`{root, commit, steps}`).
//!
//! Finding the commit that broke something (see [`bisect`]): `bisect` (`{root}`) → the search
//! under way or null; `bisectStart` (`{root, good, bad, command?}`), `bisectMark` (`{root,
//! commit?, verdict}`), `bisectTest` (`{root, command}`) has a command say of each commit
//! whether it works, until `bisectHalt` (`{root}`) or the end; `bisectEnd` (`{root}`).
//!
//! It makes projects by cloning a repository: the generator `clone` of the platform's point
//! `org.devlive.devforge.platform.projectGenerator` (see [`remotes::clone`]).
//!
//! Conflicts (see [`conflicts`]): `mergeSides` (`{root, path}`) → the three versions for the
//! merge editor; `resolve` (`{root, path, text}`); `acceptSide` (`{root, paths, side}`, `ours`
//! or `theirs`); `abort` and `proceed` (`{root}`) for the operation in progress, which `view`
//! gives as each repository's `operation`.
//!
//! A root must be one of the project's repositories. Writes to a repository run one at a time;
//! after one, the windows hear [`CHANGED`] (`{root}`).
//!
//! It annotates files with who last changed each line: the extension `blame` (implementation
//! `blame`) of the platform's point `org.devlive.devforge.platform.lineAnnotator` answers
//! `annotate` (`{path, text}`, see [`blame`]).

pub mod agent;
pub mod between;
pub mod bisect;
pub mod blame;
pub mod branches;
pub mod changes;
pub mod commits;
pub mod conflicts;
pub mod git;
pub mod history;
pub mod marks;
pub mod ops;
pub mod patch;
pub mod rebase;
pub mod remotes;
pub mod repos;
pub mod review;
pub mod stash;
pub mod status;
pub mod tags;
pub mod worktrees;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Host, Plugin, Serial, UiCaller};
use serde_json::{Value, json};

use crate::git::Git;
use crate::worktrees::Wanted;

/// The method the platform asks line annotators.
pub const ANNOTATE: &str = "annotate";

/// The topic the window hears on when a repository changed through it: `{root}`.
pub const CHANGED: &str = "changed";

/// The event of a task the user cancelled: `{key}`.
const TASK_CANCELLED: &str = "platform.task.cancelled";

/// The Git plugin as the IDE runs it; calls run at the same time. Clones are the same plugin.
#[derive(Debug, Default, Clone)]
pub struct GitPlugin {
    /// The git to run; this machine's unless a test says otherwise.
    program: Option<PathBuf>,
    /// Writes to a repository, one at a time.
    writing: Serial<PathBuf>,
    /// The marks on the files of the projects shown (see [`marks`]).
    marks: Arc<marks::Watcher>,
    /// The repositories where a command looks for the commit that broke something, and what
    /// stops each.
    testing: Arc<Mutex<HashMap<PathBuf, Arc<AtomicBool>>>>,
}

#[derive(Debug, serde::Deserialize)]
struct BisectArgs {
    root: PathBuf,
    #[serde(default)]
    good: String,
    #[serde(default)]
    bad: String,
    #[serde(default)]
    command: String,
}

#[derive(Debug, serde::Deserialize)]
struct MarkArgs {
    root: PathBuf,
    #[serde(default)]
    commit: Option<String>,
    verdict: bisect::Verdict,
}

/// The task of the command run at `root`.
fn testing_key(root: &Path) -> String {
    format!("bisect:{}", root.display())
}

#[derive(Debug, serde::Deserialize)]
struct RootArgs {
    root: PathBuf,
}

#[derive(Debug, serde::Deserialize)]
struct RemoteArgs {
    root: PathBuf,
    #[serde(default)]
    force: bool,
}

/// The setting saying how the branch takes its upstream's commits: `merge` or `rebase`.
pub const UPDATE_METHOD: &str = "git.updateMethod";

/// The user's account for `at`, from the plugins offering accounts; none when there is no
/// such account (git then asks the user's own credential helpers).
fn account_credential(host: &Host, at: &str) -> Option<remotes::Credential> {
    let answer = host
        .request("accounts/credential", json!({ "host": at }))
        .ok()?;
    let username = answer["username"].as_str()?;
    let password = answer["password"].as_str()?;
    Some((username.to_string(), password.to_string()))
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
#[serde(rename_all = "camelCase")]
struct LogArgs {
    root: PathBuf,
    #[serde(default = "default_limit")]
    limit: usize,
    #[serde(default)]
    all: bool,
    /// Only the commits `between.branch` has and `between.base` does not.
    #[serde(default)]
    between: Option<PairArgs>,
    /// Only the commits that changed this file (absolute, or relative to the root).
    #[serde(default)]
    path: Option<PathBuf>,
    #[serde(default)]
    filter: history::Filter,
}

/// Two branches by name, or `HEAD`.
#[derive(Debug, serde::Deserialize)]
struct PairArgs {
    base: String,
    branch: String,
}

#[derive(Debug, serde::Deserialize)]
struct CompareBranchesArgs {
    root: PathBuf,
    #[serde(flatten)]
    pair: PairArgs,
}

#[derive(Debug, serde::Deserialize)]
struct SidesArgs {
    root: PathBuf,
    from: String,
    to: String,
    path: String,
    #[serde(default)]
    orig: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
struct ResetArgs {
    root: PathBuf,
    commit: String,
    mode: commits::Reset,
}

#[derive(Debug, serde::Deserialize)]
struct StashArgs {
    root: PathBuf,
    #[serde(default)]
    message: String,
    paths: Vec<String>,
}

#[derive(Debug, serde::Deserialize)]
struct StashActArgs {
    root: PathBuf,
    commit: String,
    action: stash::Action,
}

fn default_limit() -> usize {
    500
}

#[derive(Debug, serde::Deserialize)]
struct RevisionArgs {
    root: PathBuf,
    commit: String,
}

#[derive(Debug, serde::Deserialize)]
struct RevisionPathArgs {
    root: PathBuf,
    commit: String,
    path: String,
    #[serde(default)]
    orig: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
struct BranchArgs {
    root: PathBuf,
    name: String,
    #[serde(default)]
    start: Option<String>,
    #[serde(default)]
    switch: bool,
    #[serde(default)]
    force: bool,
}

#[derive(Debug, serde::Deserialize)]
struct WorktreeArgs {
    root: PathBuf,
    path: PathBuf,
    /// The branch to check out there.
    #[serde(default)]
    branch: String,
    /// Whether that branch is to be made.
    #[serde(default)]
    new: bool,
    #[serde(default)]
    force: bool,
}

#[derive(Debug, serde::Deserialize)]
struct TagArgs {
    root: PathBuf,
    name: String,
    #[serde(default)]
    commit: String,
    #[serde(default)]
    message: String,
}

#[derive(Debug, serde::Deserialize)]
struct RebaseArgs {
    root: PathBuf,
    commit: String,
    steps: Vec<rebase::Step>,
}

#[derive(Debug, serde::Deserialize)]
struct GenerateArgs {
    directory: PathBuf,
    options: remotes::CloneOptions,
}

#[derive(Debug, serde::Deserialize)]
struct ResolveArgs {
    root: PathBuf,
    path: String,
    #[serde(default)]
    text: String,
}

#[derive(Debug, serde::Deserialize)]
struct SideArgs {
    root: PathBuf,
    paths: Vec<String>,
    side: conflicts::Side,
}

#[derive(Debug, serde::Deserialize)]
struct AnnotateArgs {
    path: PathBuf,
    #[serde(default)]
    text: String,
}

#[derive(Debug, serde::Deserialize)]
struct PatchArgs {
    root: PathBuf,
    /// The commit to make one of; the changes of `paths` when there is none.
    #[serde(default)]
    commit: Option<String>,
    #[serde(default)]
    paths: Vec<String>,
    /// The file to write; the text is answered when there is none.
    #[serde(default)]
    to: Option<PathBuf>,
}

#[derive(Debug, serde::Deserialize)]
struct ApplyArgs {
    root: PathBuf,
    source: patch::Source,
    #[serde(default)]
    files: Vec<usize>,
    #[serde(default)]
    merge: bool,
}

#[derive(Debug, serde::Deserialize)]
struct DiffArgs {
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

/// Where a commit's message is put on its way to git.
fn scratch() -> PathBuf {
    std::env::var_os("DEVFORGE_PLUGIN_DATA")
        .filter(|value| !value.is_empty())
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join("messages")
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
                "issue": status.branch.name.as_deref().and_then(|b| ops::issue_of(&git, &root, b)),
                "branch": status.branch,
                "changes": changes,
                "operation": conflicts::operation(&git, &root)?,
            }));
        }
        Ok(json!({ "repositories": repositories }))
    }

    /// The branch each repository of `project` has checked out.
    pub fn heads(&self, project: &Path) -> Result<Value> {
        let roots = repos::repositories(project);
        if roots.is_empty() {
            return Ok(json!({ "repositories": [] }));
        }
        let git = self.git()?;
        let mut repositories = Vec::with_capacity(roots.len());
        for root in roots {
            let out = git.text(
                &root,
                &[
                    "status",
                    "--porcelain=v2",
                    "--branch",
                    "-z",
                    "--untracked-files=no",
                    "--ignore-submodules",
                ],
                None,
            )?;
            repositories.push(json!({
                "root": root,
                "name": name_of(&root),
                "branch": status::parse(&out).branch,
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
        self.write_at(host, &Self::repository(project, root)?, write)
    }

    fn write_at(
        &self,
        host: &Host,
        root: &Path,
        write: impl FnOnce(&Git, &Path) -> Result<Value>,
    ) -> Result<Value> {
        let git = self.git()?;
        let done = self.writing.run(root.to_path_buf(), || write(&git, root));
        let data = json!({ "root": root });
        if let Err(error) = host.emit(None, CHANGED, data) {
            eprintln!("git: the commit window was not told of a change: {error}");
        }
        self.marks.wake();
        done
    }

    fn testing(&self) -> MutexGuard<'_, HashMap<PathBuf, Arc<AtomicBool>>> {
        self.testing.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Fails while a command looks through the commits of `root`.
    fn check_untested(&self, root: &Path) -> Result<()> {
        if self.testing().contains_key(root) {
            return Err(Error::new("git.bisect-testing"));
        }
        Ok(())
    }

    /// Has `command` say of each commit whether it works, as a task of `project`, until the one
    /// that broke it is known.
    fn test(&self, host: &Host, project: &Path, root: PathBuf, command: String) -> Result<()> {
        if command.trim().is_empty() {
            return Err(Error::new("git.bisect-no-command"));
        }
        if bisect::state(&self.git()?, &root)?.is_none() {
            return Err(Error::new("git.no-bisect"));
        }
        let stopped = Arc::new(AtomicBool::new(false));
        {
            let mut testing = self.testing();
            if testing.contains_key(&root) {
                return Err(Error::new("git.bisect-testing"));
            }
            testing.insert(root.clone(), Arc::clone(&stopped));
        }
        let key = testing_key(&root);
        let params = json!({ "command": command });
        let task = host.start_project_task(project, &key, "task.bisect", params, true);
        let task = match task {
            Ok(task) => task,
            Err(error) => {
                self.testing().remove(&root);
                return Err(error);
            }
        };
        let (this, host) = (self.clone(), host.clone());
        // Where the project is in the repository, unless the repository is in the project.
        let at = if project.starts_with(&root) {
            project.to_path_buf()
        } else {
            root.clone()
        };
        std::thread::spawn(move || {
            let say = |line: &str| {
                let _ = task.log("info", line);
            };
            let look = || -> Result<()> {
                loop {
                    let Some(search) = bisect::state(&this.git()?, &root)? else {
                        return Ok(());
                    };
                    if search.over() {
                        return Ok(());
                    }
                    let short: String = search.current.hash.chars().take(8).collect();
                    say(&format!("{short} {}", search.current.subject));
                    let verdict = bisect::test(&at, &command, &stopped, &say)?;
                    this.write_at(&host, &root, |git, root| {
                        bisect::mark(git, root, None, verdict).map(|()| Value::Null)
                    })?;
                }
            };
            let looked = look();
            this.testing().remove(&root);
            let error = looked.as_ref().err().filter(|error| !error.is_cancelled());
            let data = json!({ "root": root, "error": error });
            if let Err(error) = host.emit(None, "bisected", data) {
                eprintln!("git: the log window was not told of the end: {error}");
            }
            let _ = match &looked {
                Ok(()) => task.succeed(),
                Err(error) => task.fail(error),
            };
        });
        Ok(())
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
            "diff" => {
                let DiffArgs { root, paths } = parse(params)?;
                let root = Self::repository(project, &root)?;
                ops::diff(&self.git()?, &root, &paths).map(Value::String)
            }
            "lastMessage" => {
                let RootArgs { root } = parse(params)?;
                let root = Self::repository(project, &root)?;
                ops::last_message(&self.git()?, &root).map(Value::String)
            }
            "review" => {
                let CommitArgs { root, commit } = parse(params)?;
                let root = Self::repository(project, &root)?;
                let values = review::SETTINGS.map(|name| host.setting(name).ok().flatten());
                let rules = review::Rules::from_values(values);
                review::review(&self.git()?, &root, &commit, &rules)
            }
            "template" => {
                let RootArgs { root } = parse(params)?;
                let root = Self::repository(project, &root)?;
                Ok(Value::String(review::template(&self.git()?, &root)))
            }
            "commit" => {
                let CommitArgs { root, commit } = parse(params)?;
                self.write(host, project, &root, |git, root| {
                    ops::commit(git, root, &commit, &scratch())
                })
            }
            "heads" => self.heads(project),
            "log" => {
                let LogArgs {
                    root,
                    limit,
                    all,
                    between,
                    path,
                    filter,
                } = parse(params)?;
                let root = Self::repository(project, &root)?;
                let path = path.map(|path| {
                    path.strip_prefix(&root)
                        .unwrap_or(&path)
                        .to_string_lossy()
                        .replace('\\', "/")
                });
                let git = self.git()?;
                let tips = between
                    .map(|PairArgs { base, branch }| {
                        Ok::<_, Error>((
                            between::tip(&git, &root, &base)?,
                            between::tip(&git, &root, &branch)?,
                        ))
                    })
                    .transpose()?;
                let which = match &tips {
                    Some((base, branch)) => history::Which::Between { base, branch },
                    None if all => history::Which::All,
                    None => history::Which::Head,
                };
                history::log(&git, &root, limit, which, path.as_deref(), &filter)
            }
            "compareBranches" => {
                let CompareBranchesArgs { root, pair } = parse(params)?;
                let root = Self::repository(project, &root)?;
                between::compare(&self.git()?, &root, &pair.base, &pair.branch)
            }
            "compareBetween" => {
                let SidesArgs {
                    root,
                    from,
                    to,
                    path,
                    orig,
                } = parse(params)?;
                let root = Self::repository(project, &root)?;
                between::sides(&self.git()?, &root, &from, &to, &path, orig.as_deref())
            }
            "details" => {
                let RevisionArgs { root, commit } = parse(params)?;
                let root = Self::repository(project, &root)?;
                history::details(&self.git()?, &root, &commit)
            }
            "compareAt" => {
                let RevisionPathArgs {
                    root,
                    commit,
                    path,
                    orig,
                } = parse(params)?;
                let root = Self::repository(project, &root)?;
                history::compare_at(&self.git()?, &root, &commit, &path, orig.as_deref())
            }
            "branches" => {
                let RootArgs { root } = parse(params)?;
                let root = Self::repository(project, &root)?;
                branches::list(&self.git()?, &root)
            }
            "checkout" => {
                let BranchArgs { root, name, .. } = parse(params)?;
                self.write(host, project, &root, |git, root| {
                    branches::checkout(git, root, &name).map(|()| Value::Null)
                })
            }
            "newBranch" => {
                let BranchArgs {
                    root,
                    name,
                    start,
                    switch,
                    ..
                } = parse(params)?;
                self.write(host, project, &root, |git, root| {
                    branches::create(git, root, &name, start.as_deref(), switch)
                        .map(|()| Value::Null)
                })
            }
            "deleteBranch" => {
                let BranchArgs {
                    root, name, force, ..
                } = parse(params)?;
                self.write(host, project, &root, |git, root| {
                    branches::delete(git, root, &name, force).map(|()| Value::Null)
                })
            }
            "worktrees" => {
                let RootArgs { root } = parse(params)?;
                let root = Self::repository(project, &root)?;
                worktrees::list(&self.git()?, &root)
            }
            "newWorktree" => {
                let args: WorktreeArgs = parse(params)?;
                self.write(host, project, &args.root, |git, root| {
                    let wanted = if args.new {
                        Wanted::New(&args.branch)
                    } else {
                        Wanted::Existing(&args.branch)
                    };
                    worktrees::add(git, root, &args.path, &wanted)
                })
            }
            "removeWorktree" => {
                let args: WorktreeArgs = parse(params)?;
                self.write(host, project, &args.root, |git, root| {
                    worktrees::remove(git, root, &args.path, args.force).map(|()| Value::Null)
                })
            }
            "cherryPick" | "revert" | "checkoutCommit" => {
                let RevisionArgs { root, commit } = parse(params)?;
                self.write(host, project, &root, |git, root| match method {
                    "cherryPick" => commits::cherry_pick(git, root, &commit),
                    "revert" => commits::revert(git, root, &commit),
                    _ => commits::checkout(git, root, &commit).map(|()| Value::Null),
                })
            }
            "reset" => {
                let ResetArgs { root, commit, mode } = parse(params)?;
                self.write(host, project, &root, |git, root| {
                    commits::reset(git, root, &commit, mode).map(|()| Value::Null)
                })
            }
            "newTag" | "deleteTag" | "pushTag" => {
                let TagArgs {
                    root,
                    name,
                    commit,
                    message,
                } = parse(params)?;
                self.write(host, project, &root, |git, root| match method {
                    "newTag" => {
                        tags::create(git, root, &name, &commit, &message).map(|()| Value::Null)
                    }
                    "deleteTag" => tags::delete(git, root, &name).map(|()| Value::Null),
                    _ => {
                        let auth = remotes::Auth::new(|at| account_credential(host, at));
                        tags::push(git, root, &name, &auth)
                    }
                })
            }
            "rebasePlan" => {
                let RevisionArgs { root, commit } = parse(params)?;
                let root = Self::repository(project, &root)?;
                rebase::plan(&self.git()?, &root, &commit)
            }
            "rebase" => {
                let RebaseArgs {
                    root,
                    commit,
                    steps,
                } = parse(params)?;
                self.write(host, project, &root, |git, root| {
                    rebase::run(git, root, &commit, &steps)
                })
            }
            "bisect" => {
                let RootArgs { root } = parse(params)?;
                let root = Self::repository(project, &root)?;
                bisect::view(&self.git()?, &root, self.testing().contains_key(&root))
            }
            "bisectStart" => {
                let BisectArgs {
                    root,
                    good,
                    bad,
                    command,
                } = parse(params)?;
                self.write(host, project, &root, |git, root| {
                    bisect::start(git, root, &good, &bad).map(|()| Value::Null)
                })?;
                if !command.trim().is_empty() {
                    self.test(host, project, root, command)?;
                }
                Ok(Value::Null)
            }
            "bisectMark" => {
                let MarkArgs {
                    root,
                    commit,
                    verdict,
                } = parse(params)?;
                self.check_untested(&root)?;
                self.write(host, project, &root, |git, root| {
                    bisect::mark(git, root, commit.as_deref(), verdict).map(|()| Value::Null)
                })
            }
            "bisectTest" => {
                let BisectArgs { root, command, .. } = parse(params)?;
                let root = Self::repository(project, &root)?;
                self.test(host, project, root, command)?;
                Ok(Value::Null)
            }
            "bisectHalt" => {
                let RootArgs { root } = parse(params)?;
                if let Some(stopped) = self.testing().get(&root) {
                    stopped.store(true, Ordering::Relaxed);
                }
                Ok(Value::Null)
            }
            "bisectEnd" => {
                let RootArgs { root } = parse(params)?;
                self.check_untested(&root)?;
                self.write(host, project, &root, |git, root| {
                    bisect::end(git, root).map(|()| Value::Null)
                })
            }
            "leaving" => {
                let RevisionArgs { root, commit } = parse(params)?;
                let root = Self::repository(project, &root)?;
                commits::leaving(&self.git()?, &root, &commit)
            }
            "outgoing" => {
                let RootArgs { root } = parse(params)?;
                let root = Self::repository(project, &root)?;
                remotes::outgoing(&self.git()?, &root)
            }
            "stashes" => {
                let RootArgs { root } = parse(params)?;
                let root = Self::repository(project, &root)?;
                stash::list(&self.git()?, &root)
            }
            "stashDetails" => {
                let RevisionArgs { root, commit } = parse(params)?;
                let root = Self::repository(project, &root)?;
                stash::details(&self.git()?, &root, &commit)
            }
            "stash" => {
                let StashArgs {
                    root,
                    message,
                    paths,
                } = parse(params)?;
                self.write(host, project, &root, |git, root| {
                    stash::push(git, root, &message, &paths).map(|()| Value::Null)
                })
            }
            "stashAct" => {
                let StashActArgs {
                    root,
                    commit,
                    action,
                } = parse(params)?;
                self.write(host, project, &root, |git, root| {
                    stash::act(git, root, &commit, action)
                })
            }
            "mergeSides" => {
                let ResolveArgs { root, path, .. } = parse(params)?;
                let root = Self::repository(project, &root)?;
                conflicts::sides(&self.git()?, &root, &path)
            }
            "resolve" => {
                let ResolveArgs { root, path, text } = parse(params)?;
                self.write(host, project, &root, |git, root| {
                    conflicts::resolve(git, root, &path, &text).map(|()| Value::Null)
                })
            }
            "markResolved" => {
                let PathsArgs { root, paths } = parse(params)?;
                self.write(host, project, &root, |git, root| {
                    conflicts::mark(git, root, &paths).map(|()| Value::Null)
                })
            }
            "acceptSide" => {
                let SideArgs { root, paths, side } = parse(params)?;
                self.write(host, project, &root, |git, root| {
                    conflicts::accept(git, root, &paths, side).map(|()| Value::Null)
                })
            }
            "abort" => {
                let RootArgs { root } = parse(params)?;
                self.write(host, project, &root, |git, root| {
                    conflicts::abort(git, root).map(|()| Value::Null)
                })
            }
            "proceed" => {
                let RootArgs { root } = parse(params)?;
                self.write(host, project, &root, |git, root| {
                    conflicts::proceed(git, root).map(|()| Value::Null)
                })
            }
            "fetch" | "pull" | "push" => {
                let RemoteArgs { root, force } = parse(params)?;
                let rebase = host
                    .setting(UPDATE_METHOD)
                    .ok()
                    .flatten()
                    .is_some_and(|value| value == "rebase");
                self.write(host, project, &root, |git, root| {
                    let auth = remotes::Auth::new(|at| account_credential(host, at));
                    match method {
                        "fetch" => remotes::fetch(git, root, &auth),
                        "pull" => remotes::pull(git, root, rebase, &auth),
                        _ => remotes::push(git, root, force, &auth),
                    }
                })
            }
            "patch" => {
                let PatchArgs {
                    root,
                    commit,
                    paths,
                    to,
                } = parse(params)?;
                let root = Self::repository(project, &root)?;
                let git = self.git()?;
                let made = match commit {
                    Some(commit) => patch::of_commit(&git, &root, &commit)?,
                    None => patch::of_changes(&git, &root, &paths, &scratch())?,
                };
                patch::give(made, to.as_deref())
            }
            "patchView" => {
                let ApplyArgs { root, source, .. } = parse(params)?;
                let root = Self::repository(project, &root)?;
                patch::view(&self.git()?, &root, &source)
            }
            "patchApply" => {
                let ApplyArgs {
                    root,
                    source,
                    files,
                    merge,
                } = parse(params)?;
                self.write(host, project, &root, |git, root| {
                    patch::apply(git, root, &source, &files, merge)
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
    /// Keeps the marks of the projects the IDE shows current.
    fn event(&self, cx: &Cx, topic: &str, event: Value) {
        match topic {
            "platform.project.opened" => {
                let (Some(window), Some(project)) =
                    (event["window"].as_str(), event["project"].as_str())
                else {
                    return;
                };
                match self.git() {
                    Ok(git) => self
                        .marks
                        .opened(cx.host(), git, window, PathBuf::from(project)),
                    Err(error) => eprintln!("git: no marks without git: {error}"),
                }
            }
            "platform.window.closed" => {
                if let Some(window) = event["window"].as_str() {
                    self.marks.closed(cx.host(), window);
                }
            }
            "platform.document.saved" => self.marks.wake(),
            TASK_CANCELLED => {
                let testing = self.testing();
                let mut keys = testing.iter();
                if let Some((_, stopped)) = keys.find(|(root, _)| event["key"] == testing_key(root))
                {
                    stopped.store(true, Ordering::Relaxed);
                }
            }
            _ => {}
        }
    }

    fn call_extension(
        &self,
        cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            ("blame", blame_method) if blame_method == ANNOTATE => {
                let AnnotateArgs { path, text } = parse(args)?;
                blame::annotate(&self.git()?, &path, &text)
            }
            ("clone", "generate") => {
                let GenerateArgs { directory, options } = parse(args)?;
                let auth = remotes::Auth::new(|at| account_credential(cx.host(), at));
                remotes::clone(&self.git()?, &directory, &options, &auth).map(|()| Value::Null)
            }
            ("agent", "run") => match agent::asked(&args)? {
                Some(act) => self.write_at(cx.host(), &act.root, |git, _| {
                    let auth = remotes::Auth::new(|at| account_credential(cx.host(), at));
                    agent::act(git, &act, &scratch(), &auth)
                }),
                None => agent::run(&self.git()?, args),
            },
            ("changes", "base") => {
                let AnnotateArgs { path, .. } = parse(args)?;
                changes::base(&self.git()?, &path)
            }
            ("changes", "stage") => {
                let AnnotateArgs { path, text } = parse(args)?;
                let staged = changes::stage(&self.git()?, &path, &text);
                if let Some(root) = blame::repository_of(&path)
                    && let Err(error) = cx.host().emit(None, CHANGED, json!({ "root": root }))
                {
                    eprintln!("git: the commit window was not told of a change: {error}");
                }
                self.marks.wake();
                staged
            }
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }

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
