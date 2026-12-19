//! The marks the plugin puts on a project's files (the platform's `decorations/files`): each
//! changed, untracked, ignored or conflicting file of its repositories, from
//! `git status --porcelain=v2 -z --untracked-files=normal --ignored=traditional`, which prints
//! an untracked or ignored folder once rather than every file in it.
//!
//! [`Watcher`] keeps the projects of the IDE's windows (from `platform.project.opened` and
//! `platform.window.closed`) and looks at their repositories every [`EVERY`], or at once when
//! woken (a file saved, a commit), sending a project's marks only when they changed.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use devforge_process_sdk::Host;
use serde_json::{Value, json};

use crate::git::Git;
use crate::repos;
use crate::status::{self, State};

/// What `git status` is run with.
pub const ARGS: &[&str] = &[
    "status",
    "--porcelain=v2",
    "-z",
    "--untracked-files=normal",
    "--ignored=traditional",
];
/// How often the repositories are looked at when nothing wakes the watcher.
pub const EVERY: Duration = Duration::from_secs(3);
/// The platform's notification for marks.
pub const SET: &str = "decorations/files";

fn entry(root: &Path, path: &str, kind: &str) -> Value {
    let folder = path.ends_with('/');
    let full = root.join(path.trim_end_matches('/'));
    if folder {
        json!({ "path": full, "kind": kind, "folder": true })
    } else {
        json!({ "path": full, "kind": kind })
    }
}

/// The marks of the repository at `root` from what `git status` with [`ARGS`] printed.
pub fn entries(root: &Path, output: &str) -> Vec<Value> {
    let parsed = status::parse(output);
    let mut found: Vec<Value> = parsed
        .changes
        .iter()
        .map(|change| {
            let kind = match change.state() {
                State::Added => "added",
                State::Modified => "modified",
                State::Deleted => "deleted",
                State::Renamed => "renamed",
                State::Unversioned => "untracked",
                State::Conflict => "conflict",
            };
            entry(root, &change.path, kind)
        })
        .collect();
    found.extend(
        parsed
            .ignored
            .iter()
            .map(|path| entry(root, path, "ignored")),
    );
    found
}

/// The marks of every repository of the project at `project`.
pub fn of_project(git: &Git, project: &Path) -> Vec<Value> {
    let mut found = Vec::new();
    for root in repos::repositories(project) {
        // A repository git cannot read now (being written) is looked at next round.
        if let Ok(output) = git.text(&root, ARGS, None) {
            found.extend(entries(&root, &output));
        }
    }
    found
}

#[derive(Debug, Default)]
struct Watched {
    /// The windows showing each project.
    projects: BTreeMap<PathBuf, BTreeSet<String>>,
    /// What was sent for each project.
    sent: BTreeMap<PathBuf, Vec<Value>>,
    /// Asked to look again before the next round.
    woken: bool,
    /// The thread runs.
    running: bool,
}

/// Looks after the marks of the projects the IDE shows.
#[derive(Debug, Default)]
pub struct Watcher {
    state: Mutex<Watched>,
    wake: Condvar,
}

impl Watcher {
    fn state(&self) -> std::sync::MutexGuard<'_, Watched> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Window `window` shows the project at `project`; starts the thread the first time.
    pub fn opened(self: &Arc<Self>, host: &Host, git: Git, window: &str, project: PathBuf) {
        let start = {
            let mut state = self.state();
            state
                .projects
                .entry(project)
                .or_default()
                .insert(window.to_string());
            state.woken = true;
            !std::mem::replace(&mut state.running, true)
        };
        self.wake.notify_all();
        if start {
            let (this, host) = (Arc::clone(self), host.clone());
            let started = std::thread::Builder::new()
                .name("git-marks".into())
                .spawn(move || this.run(&host, &git));
            if started.is_err() {
                // Without the thread there are no marks; let a later window try again.
                self.state().running = false;
            }
        }
    }

    /// Window `window` closed: the projects it alone showed lose their marks.
    pub fn closed(&self, host: &Host, window: &str) {
        let gone: Vec<PathBuf> = {
            let mut state = self.state();
            for windows in state.projects.values_mut() {
                windows.remove(window);
            }
            let gone: Vec<PathBuf> = state
                .projects
                .iter()
                .filter(|(_, windows)| windows.is_empty())
                .map(|(project, _)| project.clone())
                .collect();
            for project in &gone {
                state.projects.remove(project);
                state.sent.remove(project);
            }
            gone
        };
        for project in gone {
            let _ = host.notify(SET, json!({ "project": project, "entries": [] }));
        }
    }

    /// Looks again soon (a file saved, a repository written).
    pub fn wake(&self) {
        self.state().woken = true;
        self.wake.notify_all();
    }

    fn run(&self, host: &Host, git: &Git) {
        loop {
            let projects: Vec<PathBuf> = {
                let mut state = self.state();
                if !state.woken {
                    state = self
                        .wake
                        .wait_timeout(state, EVERY)
                        .map_or_else(|p| p.into_inner().0, |(state, _)| state);
                }
                state.woken = false;
                state.projects.keys().cloned().collect()
            };
            for project in projects {
                let marks = of_project(git, &project);
                let changed = {
                    let mut state = self.state();
                    if !state.projects.contains_key(&project)
                        || state.sent.get(&project) == Some(&marks)
                    {
                        false
                    } else {
                        state.sent.insert(project.clone(), marks.clone());
                        true
                    }
                };
                if changed
                    && host
                        .notify(SET, json!({ "project": project, "entries": marks }))
                        .is_err()
                {
                    // The IDE went away.
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "marks_test.rs"]
mod tests;
