//! A repository's history for the log window: the commits newest first (by topology, so a
//! commit comes before its parents), each with the lanes of the graph drawn beside it, and one
//! commit's files and their versions before and after it.

use std::path::Path;

use devforge_base::{Error, Result};
use serde::Serialize;
use serde_json::{Value, json};

use crate::git::Git;

/// The most commits one log asks for.
pub const MAX_COMMITS: usize = 20_000;
const FIELDS: &str = "%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%s%x1f%D%x1e";

/// A commit of the log.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Commit {
    pub hash: String,
    pub parents: Vec<String>,
    pub author: String,
    pub email: String,
    /// Seconds since 1970.
    pub time: i64,
    pub subject: String,
    /// Branches and tags pointing at it, as git decorates them (`HEAD -> main`, `tag: v1`).
    pub refs: Vec<String>,
}

/// Reads `git log` with [`FIELDS`].
pub fn parse_log(output: &str) -> Vec<Commit> {
    output
        .split('\u{1e}')
        .filter_map(|record| {
            let record = record.trim_start_matches('\n');
            let fields: Vec<&str> = record.split('\u{1f}').collect();
            if fields.len() < 7 || fields[0].is_empty() {
                return None;
            }
            Some(Commit {
                hash: fields[0].to_string(),
                parents: fields[1].split_whitespace().map(str::to_string).collect(),
                author: fields[2].to_string(),
                email: fields[3].to_string(),
                time: fields[4].trim().parse().unwrap_or(0),
                subject: fields[5].to_string(),
                refs: fields[6]
                    .split(", ")
                    .map(str::trim)
                    .filter(|r| !r.is_empty())
                    .map(str::to_string)
                    .collect(),
            })
        })
        .collect()
}

/// A line of the graph in one row: from `(x, y)` to `(x, y)`, `x` a lane, `y` 0 at the row's
/// top, 1 at its middle (the commit's dot) and 2 at its bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Segment {
    pub from: (usize, u8),
    pub to: (usize, u8),
    /// Which color the lane has.
    pub color: usize,
}

/// One row of the graph: the commit's lane and color, and the lines drawn in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub lane: usize,
    pub color: usize,
    pub segments: Vec<Segment>,
    /// How many lanes the row needs.
    pub width: usize,
}

/// The graph rows of `commits`, in order (a commit before its parents).
pub fn graph(commits: &[Commit]) -> Vec<Row> {
    // The lanes going down: the commit each one waits for, and its color.
    let mut lanes: Vec<(String, usize)> = Vec::new();
    let mut next_color = 0usize;
    let fresh = |next: &mut usize| {
        let color = *next;
        *next += 1;
        color
    };
    let mut rows = Vec::with_capacity(commits.len());
    for commit in commits {
        let top = lanes.clone();
        let lane = match top.iter().position(|(hash, _)| hash == &commit.hash) {
            Some(lane) => lane,
            None => {
                lanes.push((commit.hash.clone(), fresh(&mut next_color)));
                lanes.len() - 1
            }
        };
        let color = lanes[lane].1;
        // Other lanes that waited for this commit end here too (it was a parent of several).
        let mut bottom: Vec<(String, usize)> = Vec::new();
        let mut merged_into_commit = Vec::new();
        for (i, entry) in lanes.iter().enumerate() {
            if entry.0 == commit.hash && i != lane {
                merged_into_commit.push(i);
            }
        }
        // The lanes below: this commit's lane goes on to its first parent, unless another
        // lane already waits for it; its other parents get lanes of their own.
        for (i, entry) in lanes.iter().enumerate() {
            if merged_into_commit.contains(&i) {
                continue;
            }
            if i == lane {
                if let Some(first) = commit.parents.first()
                    && !lanes.iter().enumerate().any(|(j, other)| {
                        j != lane && &other.0 == first && !merged_into_commit.contains(&j)
                    })
                {
                    bottom.push((first.clone(), entry.1));
                }
                continue;
            }
            bottom.push(entry.clone());
        }
        // Where the commit's lane sits in `bottom`, for the extra parents to follow it.
        let mut insert_at = bottom
            .iter()
            .position(|(hash, _)| commit.parents.first() == Some(hash))
            .map_or_else(|| lane.min(bottom.len()), |at| at + 1);
        for parent in commit.parents.iter().skip(1) {
            if !bottom.iter().any(|(hash, _)| hash == parent) {
                bottom.insert(insert_at, (parent.clone(), fresh(&mut next_color)));
                insert_at += 1;
            }
        }
        let mut segments = Vec::new();
        // Lines from the top: into the dot, or on to where the lane is below.
        for (i, (hash, lane_color)) in top.iter().enumerate() {
            if hash == &commit.hash {
                segments.push(Segment {
                    from: (i, 0),
                    to: (lane, 1),
                    color: *lane_color,
                });
            } else if let Some(j) = bottom.iter().position(|(other, _)| other == hash) {
                segments.push(Segment {
                    from: (i, 0),
                    to: (j, 2),
                    color: *lane_color,
                });
            }
        }
        // Lines from the dot to each parent's lane below.
        for parent in &commit.parents {
            if let Some(j) = bottom.iter().position(|(hash, _)| hash == parent) {
                let parent_color = bottom[j].1;
                let color = if commit.parents.first() == Some(parent) {
                    color
                } else {
                    parent_color
                };
                segments.push(Segment {
                    from: (lane, 1),
                    to: (j, 2),
                    color,
                });
            }
        }
        let width = top.len().max(bottom.len()).max(lane + 1);
        rows.push(Row {
            lane,
            color,
            segments,
            width,
        });
        lanes = bottom;
    }
    rows
}

/// What the commits of a log have in common; everything when empty.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(default)]
pub struct Filter {
    /// Words of the message in any case, or the start of the commit's hash.
    pub text: String,
    /// Part of the author's name or address, in any case.
    pub author: String,
}

/// The commit `text` is the start of the hash of, if it is one the author filter takes.
fn named(git: &Git, root: &Path, filter: &Filter) -> Option<Commit> {
    let text = filter.text.trim();
    if !hash_like(text) {
        return None;
    }
    let revision = format!("{text}^{{commit}}");
    let hash = git
        .text(root, &["rev-parse", "--verify", "-q", &revision], None)
        .ok()?;
    let format = format!("--format={FIELDS}");
    let out = git
        .text(
            root,
            &["log", "-1", "--decorate=short", &format, hash.trim()],
            None,
        )
        .ok()?;
    let author = filter.author.trim().to_lowercase();
    parse_log(&out).into_iter().next().filter(|commit| {
        format!("{} <{}>", commit.author, commit.email)
            .to_lowercase()
            .contains(&author)
    })
}

/// Which commits a log has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which<'a> {
    /// Those of the branch checked out.
    Head,
    /// Those of every branch.
    All,
    /// Those of the commit `branch` that the commit `base` does not have.
    Between { base: &'a str, branch: &'a str },
}

/// The newest `limit` commits of the repository at `root`, of those `which` says, that
/// `filter` takes, each with its graph row. Filtered ones stand alone: no lines join them.
pub fn log(
    git: &Git,
    root: &Path,
    limit: usize,
    which: Which<'_>,
    path: Option<&str>,
    filter: &Filter,
) -> Result<Value> {
    let limit = limit.clamp(1, MAX_COMMITS);
    if git
        .run(root, &["rev-parse", "--verify", "-q", "HEAD"], None)
        .is_err()
        && which == Which::Head
    {
        return Ok(json!({ "commits": [], "more": false }));
    }
    let count = format!("--max-count={}", limit + 1);
    let format = format!("--format={FIELDS}");
    let mut args = vec!["log", "--topo-order", "--decorate=short", &count, &format];
    let range;
    match which {
        Which::Head => {}
        Which::All => args.push("--all"),
        Which::Between { base, branch } => {
            range = format!("{base}..{branch}");
            args.push(&range);
        }
    }
    let text = format!("--grep={}", filter.text.trim());
    let author = format!("--author={}", filter.author.trim());
    let mut filtered = false;
    for (wanted, arg) in [(&filter.text, &text), (&filter.author, &author)] {
        if !wanted.trim().is_empty() {
            filtered = true;
            args.push(arg);
        }
    }
    if filtered {
        args.extend(["--regexp-ignore-case", "--fixed-strings"]);
    }
    if let Some(path) = path {
        // Only the commits that changed the file, each joined to the one before it that did.
        args.extend(["--parents", "--", path]);
    }
    let out = git.text(root, &args, None)?;
    let mut commits = parse_log(&out);
    let more = commits.len() > limit;
    commits.truncate(limit);
    // A hash is found on any branch, but not among the commits one branch has alone.
    if path.is_none()
        && !matches!(which, Which::Between { .. })
        && let Some(named) = named(git, root, filter)
    {
        commits.retain(|commit| commit.hash != named.hash);
        commits.insert(0, named);
    }
    let rows = if filtered {
        let alone = commits.iter().map(|commit| Commit {
            hash: commit.hash.clone(),
            ..Commit::default()
        });
        graph(&alone.collect::<Vec<_>>())
    } else {
        graph(&commits)
    };
    let listed: Vec<Value> = commits
        .iter()
        .zip(rows)
        .map(|(commit, row)| json!({ "commit": commit, "graph": row }))
        .collect();
    Ok(json!({ "commits": listed, "more": more }))
}

pub(crate) fn hash_like(text: &str) -> bool {
    (4..=64).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// A file a commit changed: its path, where it was before when renamed, and how (`A`, `M`,
/// `D`, `R`, `C`, `T`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileChange {
    pub path: String,
    pub orig: Option<String>,
    pub status: char,
}

/// Reads `git diff-tree -r -M -z --name-status`.
pub fn parse_name_status(output: &str) -> Vec<FileChange> {
    let mut fields = output.split('\0').filter(|f| !f.is_empty());
    let mut files = Vec::new();
    while let Some(status) = fields.next() {
        let letter = status.chars().next().unwrap_or('M');
        if letter == 'R' || letter == 'C' {
            let (Some(orig), Some(path)) = (fields.next(), fields.next()) else {
                break;
            };
            files.push(FileChange {
                path: path.to_string(),
                orig: Some(orig.to_string()),
                status: letter,
            });
        } else if let Some(path) = fields.next() {
            files.push(FileChange {
                path: path.to_string(),
                orig: None,
                status: letter,
            });
        }
    }
    files
}

/// One commit: its message, author, committer and the files it changed against its first
/// parent (all files for a first commit).
pub fn details(git: &Git, root: &Path, hash: &str) -> Result<Value> {
    if !hash_like(hash) {
        return Err(Error::new("git.commit-unknown").with("commit", hash));
    }
    let out = git.text(
        root,
        &[
            "show",
            "-s",
            "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%cn%x1f%ct%x1f%B",
            hash,
        ],
        None,
    )?;
    let fields: Vec<&str> = out.splitn(8, '\u{1f}').collect();
    if fields.len() < 8 {
        return Err(Error::new("git.commit-unknown").with("commit", hash));
    }
    let full = fields[0].trim().to_string();
    let parents: Vec<&str> = fields[1].split_whitespace().collect();
    let changes = match parents.first() {
        Some(parent) => git.text(
            root,
            &[
                "diff-tree",
                "-r",
                "-M",
                "-z",
                "--name-status",
                parent,
                &full,
            ],
            None,
        )?,
        None => git.text(
            root,
            &[
                "diff-tree",
                "--root",
                "-r",
                "-M",
                "-z",
                "--name-status",
                &full,
            ],
            None,
        )?,
    };
    // `--root` prints the commit first.
    let changes = changes
        .strip_prefix(&format!("{full}\0"))
        .unwrap_or(&changes);
    Ok(json!({
        "hash": full,
        "parents": parents,
        "author": fields[2],
        "email": fields[3],
        "time": fields[4].trim().parse::<i64>().unwrap_or(0),
        "committer": fields[5],
        "committerTime": fields[6].trim().parse::<i64>().unwrap_or(0),
        "message": fields[7].trim_end(),
        "files": parse_name_status(changes),
    }))
}

/// What the file `path` held at `revision`; `None` when it is not there.
pub(crate) fn blob(git: &Git, root: &Path, revision: &str, path: &str) -> Result<Option<Vec<u8>>> {
    let spec = format!("{revision}:{path}");
    match git.run(root, &["cat-file", "blob", &spec], None) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.code() == "git.failed" => Ok(None),
        Err(error) => Err(error),
    }
}

/// A file a commit changed, before (in its first parent) and after it.
pub fn compare_at(
    git: &Git,
    root: &Path,
    hash: &str,
    path: &str,
    orig: Option<&str>,
) -> Result<Value> {
    if !hash_like(hash) {
        return Err(Error::new("git.commit-unknown").with("commit", hash));
    }
    let parent = format!("{hash}^");
    let has_parent = git
        .run(root, &["rev-parse", "--verify", "-q", &parent], None)
        .is_ok();
    let before = if has_parent {
        blob(git, root, &parent, orig.unwrap_or(path))?
    } else {
        None
    };
    let after = blob(git, root, hash, path)?;
    Ok(json!({
        "before": crate::ops::side_of(path, before)?,
        "after": crate::ops::side_of(path, after)?,
    }))
}

#[cfg(test)]
#[path = "history_test.rs"]
mod tests;
