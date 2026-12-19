//! A repository's status as `git status --porcelain=v2 --branch -z --untracked-files=all`
//! prints it: the branch, and each changed file with its state in the index and in the working
//! tree.

use serde::Serialize;

/// The arguments that print the status [`parse`] reads.
pub const ARGS: &[&str] = &[
    "status",
    "--porcelain=v2",
    "--branch",
    "-z",
    "--untracked-files=all",
];

/// The branch checked out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Branch {
    /// Its name; `None` when no branch is checked out (a detached head).
    pub name: Option<String>,
    /// The commit checked out; `None` before the first commit.
    pub commit: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
}

/// What a change is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// A file git tracks, changed.
    Tracked,
    /// A file git does not track yet.
    Untracked,
    /// A file with merge conflicts.
    Conflict,
}

/// How a change looks to the user, from its states in the index and the working tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Added,
    Modified,
    Deleted,
    Renamed,
    Unversioned,
    Conflict,
}

/// A changed file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    /// Its path in the repository, with `/`.
    pub path: String,
    /// Where it was before it was renamed or copied.
    pub orig: Option<String>,
    /// Its state in the index (`.` for unchanged), as git letters it.
    pub index: char,
    /// Its state in the working tree.
    pub worktree: char,
    pub kind: Kind,
}

impl Change {
    /// How it looks to the user.
    pub fn state(&self) -> State {
        match self.kind {
            Kind::Untracked => State::Unversioned,
            Kind::Conflict => State::Conflict,
            Kind::Tracked if self.orig.is_some() => State::Renamed,
            Kind::Tracked if self.index == 'A' => State::Added,
            Kind::Tracked if self.index == 'D' || self.worktree == 'D' => State::Deleted,
            Kind::Tracked => State::Modified,
        }
    }

    /// Whether the file is in the last commit (under its old name if renamed).
    pub fn in_head(&self) -> bool {
        matches!(self.kind, Kind::Tracked | Kind::Conflict) && self.index != 'A'
    }
}

/// A repository's status.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    pub branch: Branch,
    pub changes: Vec<Change>,
    /// Ignored files and folders (a folder ends with `/`), printed only with `--ignored`.
    pub ignored: Vec<String>,
}

/// Reads what `git status` with [`ARGS`] printed.
pub fn parse(output: &str) -> Status {
    let mut status = Status::default();
    let mut entries = output.split('\0');
    while let Some(entry) = entries.next() {
        if let Some(header) = entry.strip_prefix("# ") {
            branch_line(&mut status.branch, header);
            continue;
        }
        let Some((tag, rest)) = entry.split_once(' ') else {
            continue;
        };
        let change = match tag {
            "1" => tracked(rest, 7, None),
            "2" => {
                let orig = entries.next().map(str::to_string);
                tracked(rest, 8, orig)
            }
            "u" => {
                let fields: Vec<&str> = rest.splitn(10, ' ').collect();
                (fields.len() == 10).then(|| Change {
                    path: fields[9].to_string(),
                    orig: None,
                    index: letter(fields[0], 0),
                    worktree: letter(fields[0], 1),
                    kind: Kind::Conflict,
                })
            }
            "!" => {
                if !rest.is_empty() {
                    status.ignored.push(rest.to_string());
                }
                None
            }
            "?" => Some(Change {
                path: rest.to_string(),
                orig: None,
                index: '?',
                worktree: '?',
                kind: Kind::Untracked,
            }),
            _ => None,
        };
        if let Some(change) = change.filter(|c| !c.path.is_empty()) {
            status.changes.push(change);
        }
    }
    status
}

fn letter(xy: &str, at: usize) -> char {
    xy.chars().nth(at).unwrap_or('.')
}

/// An ordinary (`1`, `count` = 7 fields before the path) or renamed (`2`, 8) entry.
fn tracked(rest: &str, count: usize, orig: Option<String>) -> Option<Change> {
    let fields: Vec<&str> = rest.splitn(count + 1, ' ').collect();
    (fields.len() == count + 1).then(|| Change {
        path: fields[count].to_string(),
        orig,
        index: letter(fields[0], 0),
        worktree: letter(fields[0], 1),
        kind: Kind::Tracked,
    })
}

fn branch_line(branch: &mut Branch, header: &str) {
    let Some((key, value)) = header.split_once(' ') else {
        return;
    };
    match key {
        "branch.oid" => branch.commit = (value != "(initial)").then(|| value.to_string()),
        "branch.head" => branch.name = (value != "(detached)").then(|| value.to_string()),
        "branch.upstream" => branch.upstream = Some(value.to_string()),
        "branch.ab" => {
            for part in value.split(' ') {
                if let Some(n) = part.strip_prefix('+') {
                    branch.ahead = n.parse().unwrap_or(0);
                } else if let Some(n) = part.strip_prefix('-') {
                    branch.behind = n.parse().unwrap_or(0);
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
#[path = "status_test.rs"]
mod tests;
