//! Patches: a commit or the changes chosen as one, and applying one from a file or the
//! clipboard after a look at what it does.
//!
//! A patch is bytes: its lines are in the encodings of the files it changes. It is cut into the
//! parts of its files, which the user chooses from, by the line counts of its hunks, so a line
//! of a file that looks like a header is none.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use devforge_base::{Error, Result};
use serde_json::{Value, json};

use crate::commits::{conflicted, parents};
use crate::git::{Git, pathspecs};
use crate::ops;

/// The largest patch read.
const MAX_BYTES: u64 = 20 * 1024 * 1024;
/// How many lines of a file's part are shown.
const MAX_LINES: usize = 2000;
/// How many files are each tried by themselves when the whole patch does not fit.
const MAX_TRIED: usize = 200;

/// Where a patch comes from.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    File(PathBuf),
    Text(String),
}

fn io(path: &Path, reason: &std::io::Error) -> Error {
    Error::new("git.io")
        .with("path", path.display().to_string())
        .with("reason", reason.to_string())
}

impl Source {
    fn read(&self) -> Result<Vec<u8>> {
        match self {
            Self::Text(text) => {
                // What is copied often lacks the end of its last line, which git asks for.
                let mut bytes = text.clone().into_bytes();
                if !bytes.ends_with(b"\n") {
                    bytes.push(b'\n');
                }
                Ok(bytes)
            }
            Self::File(path) => {
                let size = std::fs::metadata(path).map_err(|e| io(path, &e))?.len();
                if size > MAX_BYTES {
                    return Err(
                        Error::new("git.patch-too-large").with("path", path.display().to_string())
                    );
                }
                std::fs::read(path).map_err(|e| io(path, &e))
            }
        }
    }
}

/// `commit` as a patch with its message and author; a merge as what it changed in the branch it
/// was made on.
pub fn of_commit(git: &Git, root: &Path, commit: &str) -> Result<Vec<u8>> {
    let parents = parents(git, root, commit)?;
    if let [first, _, ..] = &parents[..] {
        let args = [
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--binary",
            first,
            commit,
        ];
        return git.run(root, &args, None);
    }
    let args = [
        "format-patch",
        "-1",
        "--stdout",
        "--no-color",
        "--no-ext-diff",
        "--binary",
        "--root",
        commit,
    ];
    git.run(root, &args, None)
}

/// The changed files `paths` as they are now, against the last commit, new files included. The
/// index stays as it is: a copy in `scratch` takes them.
pub fn of_changes(git: &Git, root: &Path, paths: &[String], scratch: &Path) -> Result<Vec<u8>> {
    let status = ops::status(git, root)?;
    let paths = ops::commit_paths(&ops::chosen(&status, paths)?);
    if paths.is_empty() {
        return Err(Error::new("git.nothing-chosen"));
    }
    std::fs::create_dir_all(scratch).map_err(|e| io(scratch, &e))?;
    static MADE: AtomicU32 = AtomicU32::new(0);
    let made = MADE.fetch_add(1, Ordering::Relaxed);
    let copy = scratch.join(format!("index-{}-{made}", std::process::id()));
    let done = staged_in(git, root, &paths, status.branch.commit.is_some(), &copy);
    let _ = std::fs::remove_file(&copy);
    done
}

/// What `paths` as they are now change in the last commit (`head`: there is one), staged in the
/// index file `copy`.
fn staged_in(git: &Git, root: &Path, paths: &[String], head: bool, copy: &Path) -> Result<Vec<u8>> {
    let index = copy.display().to_string();
    let env = [("GIT_INDEX_FILE", index.as_str())];
    let start = if head { "HEAD" } else { "--empty" };
    git.run_with(root, &["read-tree", start], None, &env)?;
    git.run_with(
        root,
        &["add", "-A", "--pathspec-from-file=-", "--pathspec-file-nul"],
        Some(&pathspecs(paths)),
        &env,
    )?;
    let mut args = vec![
        "diff",
        "--cached",
        "--no-color",
        "--no-ext-diff",
        "--binary",
        "-M",
        "--",
    ];
    args.extend(paths.iter().map(String::as_str));
    git.run_with(root, &args, None, &env)
}

/// Gives `patch` to the user: written to `to`, else as `{text}` to copy; `git.patch-not-text`
/// when it holds text that is not UTF-8, which only a file keeps as it is.
pub fn give(patch: Vec<u8>, to: Option<&Path>) -> Result<Value> {
    if patch.is_empty() {
        return Err(Error::new("git.patch-empty"));
    }
    match to {
        Some(path) => {
            std::fs::write(path, patch).map_err(|e| io(path, &e))?;
            Ok(json!({ "path": path }))
        }
        None => String::from_utf8(patch)
            .map(|text| json!({ "text": text }))
            .map_err(|_| Error::new("git.patch-not-text")),
    }
}

/// The part of a patch for one file.
#[derive(Debug, Default, PartialEq, Eq)]
struct Part {
    bytes: Vec<u8>,
    before: Option<String>,
    after: Option<String>,
    added: usize,
    removed: usize,
    binary: bool,
    created: bool,
    deleted: bool,
}

impl Part {
    fn path(&self) -> &str {
        let name = if self.deleted {
            &self.before
        } else {
            &self.after
        };
        name.as_deref()
            .or(self.before.as_deref())
            .unwrap_or_default()
    }

    fn state(&self) -> &'static str {
        match () {
            () if self.created => "added",
            () if self.deleted => "deleted",
            () if self.before.is_some() && self.after.is_some() && self.before != self.after => {
                "renamed"
            }
            () => "modified",
        }
    }
}

/// The lines before and after of a hunk's header: `@@ -1,2 +3,4 @@` is 2 and 4.
fn counts(line: &[u8]) -> Option<(usize, usize)> {
    let text = std::str::from_utf8(line.strip_prefix(b"@@ -")?)
        .map_or_else(|error| &line[4..4 + error.valid_up_to()], str::as_bytes);
    let text = std::str::from_utf8(text).ok()?;
    let (ranges, _) = text.split_once(" @@")?;
    let (before, after) = ranges.split_once(" +")?;
    let count = |range: &str| match range.split_once(',') {
        Some((_, count)) => count.parse().ok(),
        None => Some(1),
    };
    Some((count(before)?, count(after)?))
}

/// A name in a patch, `level` folders less (`a/src/x` is `src/x`); none for `/dev/null`.
fn named(raw: &[u8], level: usize) -> Option<String> {
    let text = String::from_utf8_lossy(raw);
    // Other tools put the time after a tab.
    let text = text.split('\t').next().unwrap_or_default().trim_end();
    let text = text
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(text);
    if text == "/dev/null" {
        return None;
    }
    let mut rest = text;
    for _ in 0..level {
        rest = rest.split_once('/').map_or(rest, |(_, rest)| rest);
    }
    Some(rest.to_string())
}

/// Cuts `patch` into the parts of its files; what stands before the first is left out.
fn parts(patch: &[u8], level: usize) -> Vec<Part> {
    let lines: Vec<&[u8]> = patch.split_inclusive(|byte| *byte == b'\n').collect();
    let mut found: Vec<Part> = Vec::new();
    // Whether the part began with git's own header, which its `---` line then belongs to.
    let mut headed = false;
    let (mut before, mut after) = (0_usize, 0_usize);
    for (at, line) in lines.iter().enumerate() {
        let plain = line.trim_ascii_end();
        if before > 0 || after > 0 {
            let Some(part) = found.last_mut() else { break };
            part.bytes.extend_from_slice(line);
            match line.first() {
                Some(b'+') => {
                    after = after.saturating_sub(1);
                    part.added += 1;
                }
                Some(b'-') => {
                    before = before.saturating_sub(1);
                    part.removed += 1;
                }
                Some(b'\\') => {}
                _ => {
                    before = before.saturating_sub(1);
                    after = after.saturating_sub(1);
                }
            }
            continue;
        }
        let next = lines.get(at + 1).copied().unwrap_or_default();
        if let Some(names) = plain.strip_prefix(b"diff --git ") {
            let mut part = Part::default();
            // Only the same name twice can be told apart here; other headers follow for others.
            let text = String::from_utf8_lossy(names).into_owned();
            let half = text.len() / 2;
            if text.is_char_boundary(half) {
                let (left, right) = text.split_at(half);
                let (left, right) = (left.trim(), right.trim());
                let (left, right) = (named(left.as_bytes(), 1), named(right.as_bytes(), 1));
                if left == right {
                    (part.before, part.after) = (left, right);
                }
            }
            found.push(part);
            headed = true;
        } else if line.starts_with(b"--- ") && next.starts_with(b"+++ ") {
            if !headed {
                found.push(Part::default());
            }
            headed = false;
            if let Some(part) = found.last_mut() {
                part.before = named(&plain[4..], level);
                part.after = named(&next.trim_ascii_end()[4..], level);
                part.created |= part.before.is_none();
                part.deleted |= part.after.is_none();
            }
        }
        let Some(part) = found.last_mut() else {
            continue;
        };
        // The next commit of a series, whose message is not of this file.
        if line.starts_with(b"From ") && line.len() > 45 {
            headed = true;
        }
        part.bytes.extend_from_slice(line);
        if let Some((lines_before, lines_after)) = counts(plain) {
            (before, after) = (lines_before, lines_after);
        } else if plain.starts_with(b"new file mode") {
            part.created = true;
        } else if plain.starts_with(b"deleted file mode") {
            part.deleted = true;
        } else if let Some(name) = plain.strip_prefix(b"rename from ") {
            part.before = named(name, 0);
        } else if let Some(name) = plain.strip_prefix(b"rename to ") {
            part.after = named(name, 0);
        } else if plain == b"GIT binary patch" || plain.starts_with(b"Binary files ") {
            part.binary = true;
        }
    }
    found
}

/// Whether git would apply `patch`; what it says when not.
fn fits(git: &Git, root: &Path, patch: &[u8], level: usize, reverse: bool) -> Result<()> {
    let level = format!("-p{level}");
    let mut args = vec!["apply", "--check", &level];
    if reverse {
        args.push("--reverse");
    }
    git.run(root, &args, Some(patch)).map(drop)
}

/// `patch` cut into parts, and how many folders its names begin with that the repository does
/// not have: one (`a/`, `b/`) unless only the names as they are fit.
fn cut(git: &Git, root: &Path, patch: &[u8]) -> Result<(Vec<Part>, usize)> {
    let found = parts(patch, 1);
    if found.is_empty() {
        return Err(Error::new("git.patch-invalid"));
    }
    let bare = parts(patch, 0);
    let known = |parts: &[Part]| {
        parts
            .iter()
            .filter(|part| !part.path().is_empty() && root.join(part.path()).is_file())
            .count()
    };
    let git_made = patch.starts_with(b"diff --git ") || contains(patch, b"\ndiff --git ");
    if !git_made && (known(&bare) > known(&found) || fits(git, root, patch, 0, false).is_ok()) {
        return Ok((bare, 0));
    }
    Ok((found, 1))
}

fn contains(bytes: &[u8], wanted: &[u8]) -> bool {
    bytes.windows(wanted.len()).any(|window| window == wanted)
}

/// What the patch of `source` does to the repository: `{files: [{path, orig, state, added,
/// removed, binary, fits, reason, text, cut}]}`, `fits` being `yes`, `no` (with git's
/// `reason`) or `done` when the file has the changes already.
pub fn view(git: &Git, root: &Path, source: &Source) -> Result<Value> {
    let patch = source.read()?;
    let (parts, level) = cut(git, root, &patch)?;
    // Commits of a series build on each other, so the whole is tried first.
    let whole = fits(git, root, &patch, level, false).is_ok();
    let files: Vec<Value> = parts
        .iter()
        .enumerate()
        .map(|(at, part)| {
            let (fit, reason) = if whole || at >= MAX_TRIED {
                ("yes", None)
            } else {
                match fits(git, root, &part.bytes, level, false) {
                    Ok(()) => ("yes", None),
                    Err(_) if fits(git, root, &part.bytes, level, true).is_ok() => ("done", None),
                    Err(error) => ("no", error.params().get("reason").cloned()),
                }
            };
            let text = String::from_utf8_lossy(&part.bytes);
            let shown: Vec<&str> = text.lines().take(MAX_LINES).collect();
            json!({
                "path": part.path(),
                "orig": (part.state() == "renamed").then(|| part.before.clone()),
                "state": part.state(),
                "added": part.added,
                "removed": part.removed,
                "binary": part.binary,
                "fits": fit,
                "reason": reason,
                "text": if part.binary { String::new() } else { shown.join("\n") },
                "cut": !part.binary && text.lines().nth(MAX_LINES).is_some(),
            })
        })
        .collect();
    Ok(json!({ "files": files }))
}

/// Applies the parts `chosen` (their places in [`view`]'s files) to the files, all or none of
/// them, staging nothing. With `merge` what does not fit is merged with the version the patch
/// was made from, when the repository has it, leaving conflicts to resolve: `{conflicts}`.
pub fn apply(
    git: &Git,
    root: &Path,
    source: &Source,
    chosen: &[usize],
    merge: bool,
) -> Result<Value> {
    let (parts, level) = cut(git, root, &source.read()?)?;
    let wanted: Vec<u8> = parts
        .iter()
        .enumerate()
        .filter(|(at, _)| chosen.contains(at))
        .flat_map(|(_, part)| part.bytes.iter().copied())
        .collect();
    if wanted.is_empty() {
        return Err(Error::new("git.nothing-chosen"));
    }
    let level = format!("-p{level}");
    let mut args = vec!["apply", "--whitespace=nowarn", &level];
    if merge {
        args.push("--3way");
    }
    let before = conflicted(git, root)?;
    let Err(error) = git.run(root, &args, Some(&wanted)) else {
        return Ok(json!({ "conflicts": false }));
    };
    if merge && !before && conflicted(git, root)? {
        return Ok(json!({ "conflicts": true }));
    }
    Err(error)
}

#[cfg(test)]
#[path = "patch_test.rs"]
mod tests;
