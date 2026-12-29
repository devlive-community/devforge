//! `devforge-cpp work`: builds with CMake, or a single file with the compiler, and then runs what
//! was built, runs tests with CTest, telling the IDE's test tree about each, or serves LLDB to
//! the IDE. What to do is a [`Job`] in the variable [`JOB`].

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{BufRead, BufReader, Error, Read, Result, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use devforge_native::lldb::{self, Debugged};
use devforge_native::tests::{Ended, Lines, Tree, keep};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::project;

/// The first argument, which has the plugin's program do this.
pub const COMMAND: &str = "work";
pub const JOB: &str = "DEVFORGE_CPP_JOB";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Job {
    pub what: What,
    pub debugger: Option<Debugger>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum What {
    /// A target of CMake.
    Target {
        cmake: Cmake,
        target: String,
        run: Run,
    },
    /// A file that is compiled by itself.
    File {
        file: PathBuf,
        flags: Vec<String>,
        run: Run,
    },
    /// Tests of CTest: those called `names`, or all.
    Tests {
        cmake: Cmake,
        names: Vec<String>,
        flags: Vec<String>,
    },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Cmake {
    pub program: PathBuf,
    /// The folder of the main `CMakeLists.txt`.
    pub folder: PathBuf,
    pub build: PathBuf,
    /// The build type, such as `Debug`.
    pub kind: String,
    pub options: Vec<String>,
    /// The compiler for C chosen for the project.
    #[serde(default)]
    pub compiler: Option<PathBuf>,
}

/// How the built program is run.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Run {
    pub args: Vec<String>,
    pub cwd: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Debugger {
    pub lldb: PathBuf,
    pub port: u16,
}

/// Where a test is, as [`crate::run::test_places`] says too, for the IDE to show how it went.
pub fn location(folder: &Path, test: &str) -> Value {
    json!({ "folder": folder, "test": test })
}

/// What could not be built, whose exit code is the program's.
type Built<T> = std::result::Result<T, i32>;

/// Runs a tool, whose command line the console shows.
fn tool(program: &Path, args: &[String]) -> Result<Built<()>> {
    let name = program.file_stem().unwrap_or_default().to_string_lossy();
    println!("{name} {}", args.join(" "));
    let status = Command::new(program)
        .args(args)
        .env_remove(JOB)
        .stdin(Stdio::null())
        .status()
        .map_err(|e| Error::new(e.kind(), format!("{}: {e}", program.display())))?;
    Ok(if status.success() {
        Ok(())
    } else {
        Err(status.code().unwrap_or(1))
    })
}

/// The file in a build folder that names the compiler chosen for the project.
const CHOSEN: &str = ".devforge-compiler";

/// CMake keeps the compiler it first used in `build`; what it keeps is dropped when another is
/// chosen for the project, or none any more.
fn renew(build: &Path, compiler: Option<&Path>) -> Result<()> {
    let note = build.join(CHOSEN);
    let before = std::fs::read_to_string(&note).ok();
    let now = compiler.map(|path| path.display().to_string());
    if before == now {
        return Ok(());
    }
    let gone = |result: Result<()>| match result {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    };
    gone(std::fs::remove_file(build.join("CMakeCache.txt")))?;
    gone(std::fs::remove_dir_all(build.join("CMakeFiles")))?;
    match now {
        Some(now) => {
            std::fs::create_dir_all(build)?;
            std::fs::write(note, now)
        }
        None => gone(std::fs::remove_file(note)),
    }
}

impl Cmake {
    fn build(&self, target: Option<&str>) -> Result<Built<()>> {
        renew(&self.build, self.compiler.as_deref())?;
        project::ask(&self.build)?;
        let build = self.build.display().to_string();
        let mut args = vec![
            "-S".to_string(),
            self.folder.display().to_string(),
            "-B".into(),
            build.clone(),
            format!("-DCMAKE_BUILD_TYPE={}", self.kind),
            // For clangd.
            "-DCMAKE_EXPORT_COMPILE_COMMANDS=ON".into(),
        ];
        args.extend(self.options.iter().cloned());
        if let Err(code) = tool(&self.program, &args)? {
            return Ok(Err(code));
        }
        let mut args = vec!["--build".to_string(), build, "--config".into()];
        args.extend([self.kind.clone(), "--parallel".into()]);
        if let Some(target) = target {
            args.extend(["--target".into(), target.into()]);
        }
        tool(&self.program, &args)
    }

    fn ctest(&self, args: &[String]) -> Command {
        let name = format!("ctest{}", std::env::consts::EXE_SUFFIX);
        let mut command = Command::new(self.program.with_file_name(name));
        command
            .args(["-C", &self.kind])
            .args(args)
            .current_dir(&self.build)
            .env_remove(JOB)
            .stdin(Stdio::null());
        command
    }
}

/// The compiler of C, or C++, this computer uses.
fn compiler(c: bool) -> String {
    let (variable, usual) = match (c, cfg!(windows)) {
        (true, false) => ("CC", "cc"),
        (false, false) => ("CXX", "c++"),
        (true, true) => ("CC", "clang"),
        (false, true) => ("CXX", "clang++"),
    };
    let own = std::env::var(variable).unwrap_or_default();
    if own.is_empty() { usual.into() } else { own }
}

/// Whether that compiler works.
pub fn has_compiler(c: bool) -> bool {
    let asked = Command::new(compiler(c)).arg("--version").output();
    asked.is_ok_and(|output| output.status.success())
}

/// Compiles the file at `path`; the program.
fn compile(path: &Path, flags: &[String]) -> Result<Built<PathBuf>> {
    let compiler = compiler(project::is_c(path));
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    let folder = std::env::temp_dir()
        .join("devforge-cpp")
        .join(format!("{:x}", hasher.finish()));
    std::fs::create_dir_all(&folder)?;
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let program = folder.join(format!("{stem}{}", std::env::consts::EXE_SUFFIX));
    let mut args = vec!["-g".to_string(), path.display().to_string()];
    args.extend(flags.iter().cloned());
    args.extend(["-o".into(), program.display().to_string()]);
    Ok(tool(Path::new(&compiler), &args)?.map(|()| program))
}

/// Runs what `args` say, a `COMMAND` without more; its exit code.
pub fn main(_: &[String]) -> i32 {
    let job = std::env::var(JOB).unwrap_or_default();
    let done = serde_json::from_str::<Job>(&job)
        .map_err(Error::other)
        .and_then(|job| work(&job));
    done.unwrap_or_else(|error| {
        eprintln!("devforge-cpp: {error}");
        1
    })
}

fn work(job: &Job) -> Result<i32> {
    let debugger = job.debugger.as_ref();
    let (built, run) = match &job.what {
        What::Target { cmake, target, run } => {
            let built = cmake.build(Some(target))?.and_then(|()| {
                let all = project::executables(&cmake.build, &cmake.kind);
                let found = all.into_iter().find(|one| one.name == *target);
                found.map(|one| one.program).ok_or_else(|| {
                    eprintln!("cmake: {target} is not an executable");
                    1
                })
            });
            (built, run)
        }
        What::File { file, flags, run } => (compile(file, flags)?, run),
        What::Tests {
            cmake,
            names,
            flags,
        } => {
            return match (cmake.build(None)?, debugger) {
                (Err(code), _) => Ok(code),
                (Ok(()), Some(debugger)) => debug_test(cmake, names, debugger),
                (Ok(()), None) => test(cmake, names, flags),
            };
        }
    };
    let program = match built {
        Ok(program) => program,
        Err(code) => return Ok(code),
    };
    match debugger {
        Some(debugger) => {
            let debugged = Debugged {
                program,
                args: run.args.clone(),
                cwd: run.cwd.clone(),
                ..Debugged::default()
            };
            lldb::serve(debugger.port, &debugger.lldb, &debugged, None)
        }
        None => start(&program, run),
    }
}

/// Runs the program in place of this one where that can be, for what stops this to stop it.
fn start(program: &Path, run: &Run) -> Result<i32> {
    let mut command = Command::new(program);
    command
        .args(&run.args)
        .current_dir(&run.cwd)
        .env_remove(JOB);
    std::io::stdout().flush()?;
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(command.exec())
    }
    #[cfg(not(unix))]
    Ok(command.status()?.code().unwrap_or(1))
}

/// The pattern that only the tests called `names` match.
fn pattern(names: &[String]) -> String {
    let quoted: Vec<String> = names
        .iter()
        .map(|name| {
            let mut out = String::new();
            for c in name.chars() {
                if "\\^$.*+?()[]|".contains(c) {
                    out.push('\\');
                }
                out.push(c);
            }
            out
        })
        .collect();
    format!("^({})$", quoted.join("|"))
}

fn chosen(names: &[String]) -> Vec<String> {
    if names.is_empty() {
        Vec::new()
    } else {
        vec!["-R".into(), pattern(names)]
    }
}

fn test(cmake: &Cmake, names: &[String], flags: &[String]) -> Result<i32> {
    let mut args = vec!["-V".to_string()];
    args.extend(chosen(names));
    args.extend(flags.iter().cloned());
    println!("ctest {}", args.join(" "));
    let mut child = cmake.ctest(&args).stdout(Stdio::piped()).spawn()?;
    let mut teller = Teller::new(std::io::stdout(), &cmake.folder);
    if let Some(output) = child.stdout.take() {
        follow(output, &mut teller);
    }
    teller.end();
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

/// Reads what `ctest -V` writes and tells the IDE.
#[derive(Debug)]
struct Teller<W> {
    tree: Tree<W>,
    folder: PathBuf,
    /// The tests that run, by their numbers, with what they wrote.
    running: BTreeMap<u32, (String, String)>,
    /// Whether a test was told: before that CTest writes what it does itself.
    begun: bool,
}

/// `12` of `12: said`, and the rest.
fn numbered(line: &str) -> Option<(u32, &str)> {
    let (number, rest) = line.split_once(':')?;
    Some((number.parse().ok()?, rest.strip_prefix(' ').unwrap_or(rest)))
}

/// What CTest itself says of a test in `-V`.
fn is_own(line: &str) -> bool {
    [
        "Test command: ",
        "Working Directory: ",
        "Test timeout computed to be: ",
        "Environment variables: ",
    ]
    .iter()
    .any(|own| line.starts_with(own))
}

/// How a test ended, why, and its milliseconds: `***Exception: SegFault  0.10 sec`.
fn result(text: &str) -> (Ended, &str, Option<u64>) {
    let text = text.trim_start_matches(['.', ' ']);
    let (said, seconds) = text
        .trim_end()
        .strip_suffix(" sec")
        .and_then(|text| text.trim_end().rsplit_once(' '))
        .unwrap_or((text, ""));
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let millis = seconds
        .parse::<f64>()
        .ok()
        .map(|seconds| (seconds.max(0.0) * 1000.0) as u64);
    let said = said.trim();
    let why = said.trim_start_matches('*');
    let ended = match why {
        "Passed" => Ended::Passed,
        why if why.starts_with("Skipped") || why.contains("(Disabled)") => Ended::Skipped,
        _ => Ended::Failed,
    };
    (ended, why, millis)
}

/// The first thing a failed test said, or `why` it ended.
fn message<'a>(output: &'a str, why: &'a str) -> &'a str {
    let lines = || {
        output
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
    };
    // GoogleTest: `cart_test.cc:12: Failure`, and what was expected below.
    let mut after = lines().skip_while(|line| !line.ends_with(": Failure"));
    after
        .nth(1)
        .or_else(|| lines().find(|line| line.contains("Assertion") || line.contains("FAILED:")))
        .unwrap_or(why)
}

impl<W: Write> Teller<W> {
    fn new(out: W, folder: &Path) -> Self {
        Self {
            tree: Tree::new(out),
            folder: folder.to_path_buf(),
            running: BTreeMap::new(),
            begun: false,
        }
    }

    fn started(&mut self, number: u32, name: &str) {
        self.begun = true;
        let location = location(&self.folder, name);
        self.tree.test(name, None, name, &location);
        self.running.insert(number, (name.into(), String::new()));
    }

    fn said(&mut self, number: u32, line: &str) {
        self.tree.show(line);
        if let Some((_, output)) = self.running.get_mut(&number) {
            keep(output, line);
        }
    }

    fn finished(&mut self, number: u32, (ended, why, millis): (Ended, &str, Option<u64>)) {
        let Some((name, output)) = self.running.remove(&number) else {
            return;
        };
        if ended == Ended::Passed {
            self.tree.end(&name, ended, millis);
        } else {
            let output = output.trim_end();
            let message = message(output, why);
            self.tree
                .end_with(&name, ended, millis, Some(message), output);
        }
    }

    fn line(&mut self, line: &str) {
        let text = line.trim_start();
        if let Some((number, name)) = text.strip_prefix("Start ").and_then(|rest| {
            // The numbers are lined up.
            numbered(rest.trim_start())
        }) {
            self.started(number, name);
            return;
        }
        // `1/2 Test #1: good .....   Passed    0.38 sec`
        let end = text
            .split_once("Test ")
            .filter(|(count, _)| count.contains('/'))
            .and_then(|(_, rest)| numbered(rest.trim_start().strip_prefix('#')?));
        if let Some((number, rest)) = end {
            if !self.running.contains_key(&number) {
                // One that is not run is not started either.
                let name = rest.split(" ..").next().unwrap_or(rest);
                self.started(number, name.trim_end());
            }
            let name = self.running[&number].0.clone();
            let rest = rest.strip_prefix(&*name).unwrap_or(rest);
            self.finished(number, result(rest));
            self.tree.show(line);
            return;
        }
        match numbered(line) {
            Some((number, line)) if self.running.contains_key(&number) => {
                if !is_own(line) {
                    self.said(number, line);
                }
            }
            _ if text
                .strip_prefix("test ")
                .is_some_and(|n| n.parse::<u32>().is_ok()) => {}
            _ if self.begun || line == "No tests were found!!!" => self.tree.show(line),
            _ => {}
        }
    }

    /// CTest ended, in the middle of those that still run.
    fn end(&mut self) {
        for number in self.running.keys().copied().collect::<Vec<_>>() {
            self.finished(number, (Ended::Failed, "", None));
        }
    }
}

/// A test as CTest runs it.
#[derive(Debug, PartialEq, Eq)]
struct Single {
    name: String,
    debugged: Debugged,
}

/// The tests in what `ctest --show-only=json-v1` writes.
fn singles(text: &[u8], build: &Path) -> Vec<Single> {
    let told: Value = serde_json::from_slice(text).unwrap_or_default();
    let tests = told["tests"].as_array().into_iter().flatten();
    tests
        .filter_map(|test| {
            let mut command = test["command"].as_array()?.iter().filter_map(Value::as_str);
            let property = |name: &str| {
                let all = test["properties"].as_array().into_iter().flatten();
                let mut all = all.filter(|one| one["name"] == name);
                all.next().map(|one| &one["value"])
            };
            let env = property("ENVIRONMENT").and_then(Value::as_array);
            let env = env.into_iter().flatten().filter_map(|entry| {
                let (name, value) = entry.as_str()?.split_once('=')?;
                Some((name.to_string(), value.to_string()))
            });
            let cwd = property("WORKING_DIRECTORY").and_then(Value::as_str);
            Some(Single {
                name: test["name"].as_str()?.to_string(),
                debugged: Debugged {
                    program: command.next()?.into(),
                    args: command.map(str::to_string).collect(),
                    cwd: cwd.map_or_else(|| build.to_path_buf(), PathBuf::from),
                    env: env.collect(),
                    commands: Vec::new(),
                },
            })
        })
        .collect()
}

fn debug_test(cmake: &Cmake, names: &[String], debugger: &Debugger) -> Result<i32> {
    let mut args = vec!["--show-only=json-v1".to_string()];
    args.extend(chosen(names));
    let output = cmake.ctest(&args).stderr(Stdio::inherit()).output()?;
    let all = singles(&output.stdout, &cmake.build);
    let Some(single) = all.first() else {
        eprintln!("ctest: {} was not found", names.join(", "));
        return Ok(1);
    };
    let mut teller = Teller::new(std::io::stdout(), &cmake.folder);
    teller.started(1, &single.name);
    let mut lines = Lines::default();
    let code = lldb::serve(
        debugger.port,
        &debugger.lldb,
        &single.debugged,
        Some(&mut |text| lines.take(text, |line| teller.said(1, line))),
    )?;
    lines.rest(|line| teller.said(1, line));
    let ended = if code == 0 {
        Ended::Passed
    } else {
        Ended::Failed
    };
    teller.finished(1, (ended, "", None));
    Ok(code)
}

#[cfg(test)]
#[path = "runner_test.rs"]
mod tests;
