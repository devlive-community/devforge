//! Finding the commit that broke something (`git bisect`): from one that works and one that does
//! not, Git checks out the commit in the middle of those between, until one is left. The user
//! says of each whether it works, or a command does (see [`test`]).

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::Duration;

use devforge_base::{Error, Result, programs};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::commits;
use crate::conflicts::git_dir;
use crate::git::Git;
use crate::status::Kind;

/// Where Git keeps what was said of the commits.
const REFS: &str = "refs/bisect/";
/// The status of a command that cannot tell, as `git bisect run` takes it.
const UNKNOWN: i32 = 125;
/// How many lines of one run of the command are passed on.
const LINES: usize = 1000;

/// What is said of a commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Good,
    Bad,
    Skip,
}

/// A search under way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Search {
    /// The commit checked out.
    pub current: Commit,
    /// What was said, by commit.
    pub marks: BTreeMap<String, Verdict>,
    /// How many commits may still be it and were not looked at.
    pub left: usize,
    /// About how many of them must be.
    pub steps: u32,
    /// The commit that broke it, once it is known.
    pub found: Option<Commit>,
    /// The commits it is among when all others left were skipped.
    pub among: Vec<Commit>,
}

impl Search {
    /// Whether there is nothing more to look at.
    pub fn over(&self) -> bool {
        self.found.is_some() || !self.among.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Commit {
    pub hash: String,
    pub author: String,
    pub subject: String,
}

fn commit(git: &Git, root: &Path, hash: &str) -> Result<Commit> {
    let format = "--format=%H%x1f%an%x1f%s";
    let out = git.text(root, &["show", "-s", format, hash], None)?;
    let mut fields = out.trim_end().split('\x1f').map(String::from);
    let mut next = || fields.next().unwrap_or_default();
    Ok(Commit {
        hash: next(),
        author: next(),
        subject: next(),
    })
}

/// The words the search uses for bad and good: `git bisect start --term-new=…` may name others.
fn terms(dir: &Path) -> (String, String) {
    let text = std::fs::read_to_string(dir.join("BISECT_TERMS")).unwrap_or_default();
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let mut next = |usual: &str| lines.next().unwrap_or(usual).to_string();
    (next("bad"), next("good"))
}

/// The search under way at `root`, if there is one.
pub fn state(git: &Git, root: &Path) -> Result<Option<Search>> {
    let dir = git_dir(git, root)?;
    if !dir.join("BISECT_START").is_file() {
        return Ok(None);
    }
    let (bad, good) = terms(&dir);
    let format = "--format=%(objectname) %(refname)";
    let refs = git.text(root, &["for-each-ref", format, REFS], None)?;
    let mut marks = BTreeMap::new();
    for line in refs.lines() {
        let Some((hash, name)) = line.split_once(' ') else {
            continue;
        };
        let name = name.trim_start_matches(REFS);
        let verdict = if name == bad {
            Verdict::Bad
        } else if name.starts_with(&format!("{good}-")) {
            Verdict::Good
        } else if name.starts_with("skip-") {
            Verdict::Skip
        } else {
            continue;
        };
        marks.insert(hash.to_string(), verdict);
    }
    let mut search = Search {
        current: commit(git, root, "HEAD")?,
        marks,
        left: 0,
        steps: 0,
        found: None,
        among: Vec::new(),
    };
    let of = |wanted: Verdict| {
        let marked = search.marks.iter();
        marked.filter_map(move |(hash, verdict)| (*verdict == wanted).then_some(hash.as_str()))
    };
    let Some(broken) = of(Verdict::Bad).next() else {
        return Ok(Some(search));
    };
    let mut args = vec!["rev-list", broken, "--not"];
    args.extend(of(Verdict::Good));
    if args.len() == 3 {
        return Ok(Some(search));
    }
    let printed = git.text(root, &args, None)?;
    let between: Vec<&str> = printed.lines().collect();
    let left = between
        .iter()
        .filter(|hash| !search.marks.contains_key(**hash))
        .count();
    if between.len() == 1 {
        search.found = Some(commit(git, root, broken)?);
    } else if left == 0 {
        search.among = between
            .iter()
            .take(20)
            .map(|hash| commit(git, root, hash))
            .collect::<Result<_>>()?;
    }
    search.left = left;
    search.steps = usize::BITS - left.leading_zeros();
    Ok(Some(search))
}

/// The commit `revision` names.
fn resolved(git: &Git, root: &Path, revision: &str) -> Result<String> {
    let unknown = || Error::new("git.commit-unknown").with("commit", revision);
    if revision.is_empty() || revision.starts_with('-') {
        return Err(unknown());
    }
    let wanted = format!("{revision}^{{commit}}");
    let args = ["rev-parse", "--verify", "--quiet", &wanted];
    let out = git.text(root, &args, None).map_err(|_| unknown())?;
    Ok(out.trim().to_string())
}

/// Starts looking between `good`, which works, and `bad`, which does not.
pub fn start(git: &Git, root: &Path, good: &str, bad: &str) -> Result<()> {
    commits::check_idle(git, root)?;
    if state(git, root)?.is_some() {
        return Err(Error::new("git.bisect-in-progress"));
    }
    let status = crate::ops::status(git, root)?;
    if status.changes.iter().any(|c| c.kind != Kind::Untracked) {
        return Err(Error::new("git.rebase-uncommitted"));
    }
    let (good, bad) = (resolved(git, root, good)?, resolved(git, root, bad)?);
    let before = ["merge-base", "--is-ancestor", &bad, &good];
    if good == bad || git.run(root, &before, None).is_ok() {
        return Err(Error::new("git.bisect-order"));
    }
    let started = git.run(root, &["bisect", "start", &bad, &good, "--"], None);
    if started.is_err() {
        let _ = git.run(root, &["bisect", "reset"], None);
    }
    started.map(|_| ())
}

/// Says `verdict` of `hash`, or of the commit checked out; Git then checks out the next.
pub fn mark(git: &Git, root: &Path, hash: Option<&str>, verdict: Verdict) -> Result<()> {
    if state(git, root)?.is_none() {
        return Err(Error::new("git.no-bisect"));
    }
    let (bad, good) = terms(&git_dir(git, root)?);
    let word = match verdict {
        Verdict::Good => good.as_str(),
        Verdict::Bad => bad.as_str(),
        Verdict::Skip => "skip",
    };
    let hash = hash.map(|hash| resolved(git, root, hash)).transpose()?;
    let mut args = vec!["bisect", word];
    args.extend(hash.as_deref());
    match git.run(root, &args, None) {
        Ok(_) => Ok(()),
        // It ends so as well when only skipped commits are left.
        Err(_) if state(git, root)?.is_some_and(|search| search.over()) => Ok(()),
        Err(error) => Err(error),
    }
}

/// Ends the search and checks out what was before it.
pub fn end(git: &Git, root: &Path) -> Result<()> {
    if state(git, root)?.is_none() {
        return Err(Error::new("git.no-bisect"));
    }
    git.run(root, &["bisect", "reset"], None).map(|_| ())
}

/// What the window shows: the search with whether a command is `testing`.
pub fn view(git: &Git, root: &Path, testing: bool) -> Result<Value> {
    let Some(search) = state(git, root)? else {
        return Ok(Value::Null);
    };
    let mut view = json!(search);
    view["testing"] = json!(testing);
    Ok(view)
}

/// Sends the lines `from` gives.
fn lines(from: Option<impl Read + Send + 'static>, to: Sender<String>) {
    let Some(from) = from else { return };
    std::thread::spawn(move || {
        let mut from = BufReader::new(from);
        let mut line = Vec::new();
        while from.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            let text = String::from_utf8_lossy(&line).trim_end().to_string();
            if to.send(text).is_err() {
                return;
            }
            line.clear();
        }
    });
}

/// Ends the process `pid` and those it started.
fn kill(pid: u32) {
    let mut command = if cfg!(windows) {
        let mut command = Command::new("taskkill");
        command.args(["/T", "/F", "/PID", &pid.to_string()]);
        command
    } else {
        let mut command = Command::new("kill");
        command.args(["-KILL", "--", &format!("-{pid}")]);
        command
    };
    let _ = programs::quiet(&mut command)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Has the shell run `line` at `root` and takes its status for a verdict, as `git bisect run`
/// does: 0 works, [`UNKNOWN`] cannot tell, others up to 127 do not work. One that cannot be run
/// at all says nothing of the commit and is a failure. `say` is told what it prints.
pub fn test(root: &Path, line: &str, stopped: &AtomicBool, say: &dyn Fn(&str)) -> Result<Verdict> {
    let failed = |reason: String| {
        Error::new("git.bisect-command")
            .with("command", line)
            .with("reason", reason)
    };
    let (program, args) = programs::shell(line);
    let mut command = Command::new(program);
    programs::on_search_path(programs::give(&mut command, &args))
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command.spawn().map_err(|e| failed(e.to_string()))?;
    let (to, from) = channel();
    lines(child.stdout.take(), to.clone());
    lines(child.stderr.take(), to);
    let mut last = String::new();
    let mut said = 0;
    let mut reading = true;
    let status = loop {
        if stopped.load(Ordering::Relaxed) {
            kill(child.id());
            let _ = child.wait();
            return Err(Error::cancelled());
        }
        let next = if reading {
            from.recv_timeout(Duration::from_millis(100))
        } else {
            std::thread::sleep(Duration::from_millis(50));
            Err(RecvTimeoutError::Timeout)
        };
        match next {
            Ok(text) => {
                said += 1;
                if said <= LINES {
                    say(&text);
                }
                if !text.trim().is_empty() {
                    last = text;
                }
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => reading = false,
            Err(RecvTimeoutError::Timeout) => {}
        }
        // What it left running may keep its output open.
        if let Some(status) = child.try_wait().map_err(|e| failed(e.to_string()))? {
            break status;
        }
    };
    match status.code() {
        Some(0) => Ok(Verdict::Good),
        Some(UNKNOWN) => Ok(Verdict::Skip),
        // The shell's own: it cannot be run, or was not found.
        Some(126 | 127 | 9009) | None => Err(failed(if last.is_empty() {
            status.to_string()
        } else {
            last
        })),
        Some(1..=127) => Ok(Verdict::Bad),
        Some(_) => Err(failed(status.to_string())),
    }
}

#[cfg(test)]
#[path = "bisect_test.rs"]
mod tests;
