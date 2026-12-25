//! `devforge-rust work`: has Cargo build and then runs tests, telling the IDE's test tree about
//! each, or serves LLDB to the IDE for what was built. What to do is a [`Job`] in the variable
//! [`JOB`].
//!
//! The test harness has no output for programs in stable Rust: what it writes for people is read.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use devforge_native::lldb::{self, Debugged};
use devforge_native::tests::{Ended, Lines, Tree, keep, known};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::package::{self, Target};

/// The first argument, which has the plugin's program do this.
pub const COMMAND: &str = "work";
pub const JOB: &str = "DEVFORGE_RUST_JOB";
/// Between the parts of a test's id: its package, the flags of its target and its name.
pub const NUL: char = '\0';
/// The flag for the tests in documentation.
pub const DOC: &str = "--doc";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Job {
    pub project: PathBuf,
    pub cargo: PathBuf,
    /// Where Cargo runs.
    pub folder: PathBuf,
    /// Cargo's flags.
    pub flags: Vec<String>,
    /// The arguments of what was built.
    pub args: Vec<String>,
    /// Whether tests are run, or a program.
    pub tests: bool,
    pub debugger: Option<Debugger>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Debugger {
    pub lldb: PathBuf,
    pub port: u16,
}

/// A program Cargo built.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Built {
    program: PathBuf,
    /// The folder of its package, and that one's name.
    folder: PathBuf,
    package: String,
    target: Target,
    /// The file it starts with.
    root: PathBuf,
}

/// The program that a message of `cargo build --message-format=json` tells of; with tests or
/// not, as wanted.
fn built(line: &str, tests: bool) -> Option<Built> {
    let message: Value = serde_json::from_str(line).ok()?;
    if message["reason"] != "compiler-artifact" || message["profile"]["test"] != tests {
        return None;
    }
    let program = PathBuf::from(message["executable"].as_str()?);
    let folder = Path::new(message["manifest_path"].as_str()?)
        .parent()?
        .to_path_buf();
    let target = &message["target"];
    let name = target["name"].as_str()?.to_string();
    let target_of = match target["kind"][0].as_str()? {
        "bin" => Target::Bin(name),
        "example" => Target::Example(name),
        "test" => Target::Test(name),
        "bench" => Target::Bench(name),
        _ => Target::Lib,
    };
    Some(Built {
        program,
        package: package::name(&folder).unwrap_or_default(),
        folder,
        target: target_of,
        root: PathBuf::from(target["src_path"].as_str()?),
    })
}

/// The tests of one program, or of a package's documentation.
#[derive(Debug, Clone, Default)]
struct Suite {
    id: String,
    name: String,
    /// The file its program starts with; none of documentation.
    root: Option<PathBuf>,
    folder: PathBuf,
}

impl Suite {
    fn of(built: &Built, project: &Path) -> Self {
        let root = known(project, &built.root);
        let shown = built.root.strip_prefix(&built.folder);
        let shown = shown.unwrap_or(&built.root).display();
        Self {
            id: format!("{}{NUL}{}{NUL}", built.package, built.target.flags()),
            name: format!("{} · {shown}", built.package),
            root: Some(root),
            folder: known(project, &built.folder),
        }
    }

    fn location(&self, test: &str) -> Value {
        match &self.root {
            Some(root) => location(root, test),
            None => json!({ "folder": self.folder, "doc": test }),
        }
    }
}

/// Where a test is, as [`crate::run::test_places`] says too, for the IDE to show how it went.
pub fn location(root: &Path, test: &str) -> Value {
    json!({ "root": root, "test": test })
}

/// Reads what the test harness writes and tells the IDE.
#[derive(Debug)]
struct Teller<W> {
    tree: Tree<W>,
    suites: Vec<Suite>,
    /// By the file names of the programs.
    programs: HashMap<String, usize>,
    current: Suite,
    begun: bool,
    /// The test whose line has no result yet.
    pending: Option<String>,
    /// The failed tests that wait for what they wrote, and that.
    failed: Vec<(String, String)>,
    /// Whose output is being read.
    section: Option<usize>,
}

/// The first thing a failed test said.
fn message(output: &str) -> Option<&str> {
    let lines = || {
        output
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with("note: "))
    };
    let mut after = lines().skip_while(|line| !line.contains(" panicked at "));
    after
        .nth(1)
        .or_else(|| lines().find(|line| line.starts_with("Error: ")))
        .or_else(|| lines().next())
}

/// The name in a harness's line, without what is said of the kind of test.
fn plain(name: &str) -> &str {
    [" - should panic", " - compile fail", " - compile"]
        .iter()
        .find_map(|kind| name.strip_suffix(kind))
        .unwrap_or(name)
}

fn ended(result: &str) -> Option<Ended> {
    match result.split([' ', ',']).next()? {
        "ok" | "bench:" => Some(Ended::Passed),
        "FAILED" => Some(Ended::Failed),
        "ignored" => Some(Ended::Skipped),
        _ => None,
    }
}

impl<W: Write> Teller<W> {
    fn new(out: W, project: &Path, built: &[Built]) -> Self {
        let mut programs = HashMap::new();
        let suites: Vec<Suite> = built.iter().map(|one| Suite::of(one, project)).collect();
        for (at, one) in built.iter().enumerate() {
            let name = one.program.file_name().unwrap_or_default();
            programs.insert(name.to_string_lossy().into_owned(), at);
        }
        Self {
            tree: Tree::new(out),
            suites,
            programs,
            current: Suite::default(),
            begun: false,
            pending: None,
            failed: Vec::new(),
            section: None,
        }
    }

    /// `Running tests/api.rs (target/debug/deps/api-1a2b)`, as Cargo writes.
    fn running(&self, line: &str) -> Option<Suite> {
        let line = line.trim_start();
        if let Some(name) = line.strip_prefix("Doc-tests ") {
            // It is told as a crate, whose name has no hyphens.
            let same = |suite: &&Suite| {
                let package = suite.id.split(NUL).next().unwrap_or_default();
                package.replace('-', "_") == name
            };
            let known = self.suites.iter().find(same);
            let package = known.and_then(|suite| suite.id.split(NUL).next());
            return Some(Suite {
                id: format!("{}{NUL}{DOC}{NUL}", package.unwrap_or(name)),
                name: format!("{name} · doc"),
                root: None,
                folder: known.map(|suite| suite.folder.clone()).unwrap_or_default(),
            });
        }
        let program = line.strip_prefix("Running ")?.strip_suffix(')')?;
        let (_, program) = program.rsplit_once('(')?;
        let name = program.rsplit(['/', '\\']).next()?;
        self.programs.get(name).map(|at| self.suites[*at].clone())
    }

    /// The tests that follow are of `suite`.
    fn begin(&mut self, suite: Suite) {
        self.end(false);
        self.current = suite;
    }

    fn started(&mut self, name: &str) -> String {
        let suite = &self.current;
        if !self.begun {
            self.begun = true;
            self.tree.suite(&suite.id, &suite.name, &suite.location(""));
        }
        let id = format!("{}{name}", suite.id);
        self.tree
            .test(&id, Some(&suite.id), name, &suite.location(name));
        id
    }

    fn finished(&mut self, name: &str, ended: Ended, result: &str) {
        match ended {
            // Why comes after all have run.
            Ended::Failed => self.failed.push((name.into(), String::new())),
            Ended::Skipped => {
                let id = format!("{}{name}", self.current.id);
                let why = result.split_once(", ").map(|(_, why)| why);
                self.tree.end_with(&id, ended, None, why, "");
            }
            Ended::Passed => {
                let id = format!("{}{name}", self.current.id);
                self.tree.end(&id, ended, None);
            }
        }
    }

    /// The program ended, in the middle unless its result was `told`.
    fn end(&mut self, told: bool) {
        if let Some(name) = self.pending.take() {
            self.failed.push((name, String::new()));
        }
        self.section = None;
        let failed = !self.failed.is_empty() || !told;
        for (name, output) in std::mem::take(&mut self.failed) {
            let id = format!("{}{name}", self.current.id);
            let output = output.trim_end();
            self.tree
                .end_with(&id, Ended::Failed, None, message(output), output);
        }
        if std::mem::take(&mut self.begun) {
            let ended = if failed { Ended::Failed } else { Ended::Passed };
            self.tree.end(&self.current.id, ended, None);
        }
    }

    fn line(&mut self, line: &str) {
        self.tree.show(line);
        if let Some(suite) = self.running(line) {
            return self.begin(suite);
        }
        if line.starts_with("test result: ") {
            return self.end(true);
        }
        let header = line
            .strip_prefix("---- ")
            .and_then(|rest| rest.strip_suffix(" stdout ----"));
        if let Some(name) = header {
            let name = plain(name);
            self.section = self.failed.iter().position(|(failed, _)| failed == name);
            return;
        }
        if let Some(at) = self.section {
            if line == "failures:" {
                self.section = None;
            } else {
                keep(&mut self.failed[at].1, line);
            }
            return;
        }
        let test = line
            .strip_prefix("test ")
            .and_then(|rest| rest.split_once(" ... "));
        if let Some((name, result)) = test {
            let name = plain(name);
            self.started(name);
            match ended(result) {
                Some(ended) => self.finished(name, ended, result),
                // Something was written before its result, which is then on a line of its own.
                None => self.pending = Some(name.into()),
            }
        } else if let Some(ended) = ended(line)
            && let Some(name) = self.pending.take()
        {
            self.finished(&name, ended, line);
        }
    }
}

/// Runs what `args` say, a `COMMAND` without more; its exit code.
pub fn main(_: &[String]) -> i32 {
    let job = std::env::var(JOB).unwrap_or_default();
    let done = serde_json::from_str::<Job>(&job)
        .map_err(std::io::Error::other)
        .and_then(|job| work(&job));
    done.unwrap_or_else(|error| {
        eprintln!("devforge-rust: {error}");
        1
    })
}

fn cargo(job: &Job, args: &[&str]) -> Command {
    let shown: Vec<&str> = args
        .iter()
        .copied()
        .filter(|arg| !arg.starts_with("--message-format"))
        .collect();
    println!("cargo {}", shown.join(" "));
    let mut command = Command::new(&job.cargo);
    command
        .args(args)
        .current_dir(&job.folder)
        .env_remove(JOB)
        .stdin(Stdio::null());
    command
}

/// Has Cargo build; what it built, or its exit code when that failed.
fn build(job: &Job) -> std::io::Result<Result<Vec<Built>, i32>> {
    let mut args = if job.tests {
        vec!["test", "--no-run"]
    } else {
        vec!["build"]
    };
    args.push("--message-format=json-render-diagnostics");
    args.extend(job.flags.iter().map(String::as_str));
    let mut child = cargo(job, &args).stdout(Stdio::piped()).spawn()?;
    let mut all = Vec::new();
    if let Some(output) = child.stdout.take() {
        for line in BufReader::new(output).lines() {
            all.extend(built(&line?, job.tests));
        }
    }
    let status = child.wait()?;
    Ok(if status.success() {
        Ok(all)
    } else {
        Err(status.code().unwrap_or(1))
    })
}

fn work(job: &Job) -> std::io::Result<i32> {
    // Cargo does not build those in documentation before it runs them.
    let doc = job.flags.iter().any(|flag| flag == DOC);
    let built = if doc {
        Vec::new()
    } else {
        match build(job)? {
            Ok(built) => built,
            Err(code) => return Ok(code),
        }
    };
    if let Some(debugger) = &job.debugger {
        return debug(job, debugger, &built);
    }
    let mut args = vec!["test", "--no-fail-fast"];
    args.extend(job.flags.iter().map(String::as_str));
    if !job.args.is_empty() {
        args.push("--");
        args.extend(job.args.iter().map(String::as_str));
    }
    // Cargo names the programs in its errors, the tests are in their output: both are needed in
    // the order they were written.
    let (read, write) = std::io::pipe()?;
    let mut command = cargo(job, &args);
    // What it says is read here: colors the user's environment asks for would hide it.
    command.env("CARGO_TERM_COLOR", "never");
    command.stdout(write.try_clone()?).stderr(write);
    let mut child = command.spawn()?;
    // It holds the pipe open.
    drop(command);
    let mut teller = Teller::new(std::io::stdout(), &job.project, &built);
    follow(read, &mut teller);
    teller.end(false);
    Ok(child.wait()?.code().unwrap_or(1))
}

fn follow(read: impl Read, teller: &mut Teller<impl Write>) {
    let mut read = BufReader::new(read);
    let mut line = Vec::new();
    while matches!(read.read_until(b'\n', &mut line), Ok(count) if count > 0) {
        let text = String::from_utf8_lossy(&line);
        teller.line(text.trim_end_matches(['\n', '\r']));
        line.clear();
    }
}

/// Whether the tests that `args` choose are in `program`.
fn has_tests(program: &Built, args: &[String]) -> bool {
    let output = Command::new(&program.program)
        .args(args)
        .args(["--list", "--format=terse"])
        .current_dir(&program.folder)
        .env_remove(JOB)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    output.is_ok_and(|output| String::from_utf8_lossy(&output.stdout).contains(": test"))
}

/// LLDB's commands that have it show Rust's own types as Rust does.
fn formatters(job: &Job) -> Vec<String> {
    let rustc = job
        .cargo
        .with_file_name(format!("rustc{}", std::env::consts::EXE_SUFFIX));
    let output = Command::new(rustc)
        .args(["--print", "sysroot"])
        .current_dir(&job.folder)
        .stderr(Stdio::null())
        .output();
    let root = output.map(|output| output.stdout).unwrap_or_default();
    let root = PathBuf::from(String::from_utf8_lossy(&root).trim());
    let files = root.join("lib").join("rustlib").join("etc");
    [
        ("command script import", "lldb_lookup.py"),
        // Older versions have what to show for which type apart.
        ("command source -s true", "lldb_commands"),
    ]
    .into_iter()
    .map(|(command, file)| (command, files.join(file)))
    .filter(|(_, file)| file.is_file())
    .map(|(command, file)| format!("{command} \"{}\"", file.display()))
    .collect()
}

fn debug(job: &Job, debugger: &Debugger, built: &[Built]) -> std::io::Result<i32> {
    // Of several programs with tests that which has the wanted ones.
    let found = match built {
        [_, _, ..] if job.tests => built.iter().find(|one| has_tests(one, &job.args)),
        _ => None,
    };
    let Some(program) = found.or(built.first()) else {
        eprintln!("cargo: nothing to debug was built");
        return Ok(1);
    };
    let mut args = job.args.clone();
    if job.tests {
        // One after the other, as they are stepped through.
        args.push("--test-threads=1".into());
    }
    let debugged = Debugged {
        program: program.program.clone(),
        args,
        cwd: if job.tests {
            &program.folder
        } else {
            &job.folder
        }
        .clone(),
        commands: formatters(job),
        ..Debugged::default()
    };
    if !job.tests {
        return lldb::serve(debugger.port, &debugger.lldb, &debugged, None);
    }
    let mut teller = Teller::new(std::io::stdout(), &job.project, built);
    teller.begin(Suite::of(program, &job.project));
    let mut lines = Lines::default();
    let code = lldb::serve(
        debugger.port,
        &debugger.lldb,
        &debugged,
        Some(&mut |text| lines.take(text, |line| teller.line(line))),
    );
    lines.rest(|line| teller.line(line));
    teller.end(false);
    code
}

#[cfg(test)]
#[path = "runner_test.rs"]
mod tests;
