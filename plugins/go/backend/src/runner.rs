//! `devforge-go tests …`: runs tests and tells the IDE's test tree about each, a line of
//! `##devforge-test` and JSON.
//!
//! What it runs is `go test -json`, or Delve, whose program writes the tests as `go test -v`
//! does, which `go tool test2json` reads.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::run::{NUL, location};

/// The first argument, which has the plugin's program do this.
pub const COMMAND: &str = "tests";
/// What is run: `go test -json`, or Delve.
pub const GO: &str = "go";
pub const DELVE: &str = "delve";

/// How much of what a test wrote is kept to tell why it failed.
const KEPT: usize = 256 * 1024;

/// An event of `go test -json`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Event {
    action: String,
    package: String,
    import_path: String,
    test: String,
    output: String,
    /// Seconds.
    elapsed: f64,
    /// The import path of what was not built.
    failed_build: String,
}

/// A test that runs.
#[derive(Debug, Default)]
struct Running {
    /// Whether tests of its own were told.
    suite: bool,
    output: String,
}

/// Reads the events and writes what the IDE is to hear.
#[derive(Debug)]
pub struct Teller<W> {
    out: W,
    /// The folder of each package.
    folders: HashMap<String, PathBuf>,
    /// The packages told, and whether a test of theirs failed.
    packages: BTreeMap<String, bool>,
    running: BTreeMap<(String, String), Running>,
    /// What the compiler said, by import path, and what packages wrote outside of tests.
    said: HashMap<String, String>,
}

/// Whether `line` is of `go test`'s own reporting, which the tree shows.
fn is_frame(line: &str) -> bool {
    let line = line.trim_start().trim_start_matches('\u{16}');
    [
        "=== RUN",
        "=== PAUSE",
        "=== CONT",
        "=== NAME",
        "--- PASS",
        "--- FAIL",
        "--- SKIP",
        "--- BENCH",
    ]
    .iter()
    .any(|frame| line.starts_with(frame))
}

/// The first thing a failed test said: `shop_test.go:12: got 3`, without the place.
fn message(output: &str) -> Option<String> {
    let lines = || {
        output
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
    };
    let said = lines().find_map(|line| {
        let (place, said) = line.split_once(": ")?;
        // The compiler tells the column too.
        let file = place.trim_end_matches(|c: char| c == ':' || c.is_ascii_digit());
        (file != place && file.ends_with(".go")).then(|| said.to_string())
    });
    said.or_else(|| {
        lines()
            .find(|line| line.starts_with("panic:"))
            .or_else(|| lines().next())
            .map(str::to_string)
    })
}

fn keep(kept: &mut String, text: &str) {
    if kept.len() + text.len() <= KEPT {
        kept.push_str(text);
    }
}

impl<W: Write> Teller<W> {
    pub fn new(out: W, folders: HashMap<String, PathBuf>) -> Self {
        Self {
            out,
            folders,
            packages: BTreeMap::new(),
            running: BTreeMap::new(),
            said: HashMap::new(),
        }
    }

    fn tell(&mut self, event: &Value) {
        let _ = writeln!(self.out, "##devforge-test {event}");
        let _ = self.out.flush();
    }

    fn show(&mut self, text: &str) {
        let _ = self.out.write_all(text.as_bytes());
        let _ = self.out.flush();
    }

    fn place(&self, package: &str, test: &str) -> Value {
        // A test of a test is written in it.
        let test = test.split('/').next().unwrap_or_default();
        self.folders
            .get(package)
            .map_or(Value::Null, |folder| location(folder, test))
    }

    fn started(&mut self, package: &str, test: &str, kind: &str) {
        // The parts of a name may have slashes of their own: its parent is one that runs.
        let parent = test
            .match_indices('/')
            .rev()
            .map(|(at, _)| &test[..at])
            .find(|parent| {
                let key = (package.to_string(), (*parent).to_string());
                self.running.contains_key(&key)
            })
            .map(str::to_string);
        let (id, above, name) = match &parent {
            _ if test.is_empty() => (package.to_string(), None, package),
            Some(parent) => (
                format!("{package}{NUL}{test}"),
                Some(format!("{package}{NUL}{parent}")),
                &test[parent.len() + 1..],
            ),
            None => (
                format!("{package}{NUL}{test}"),
                Some(package.to_string()),
                test,
            ),
        };
        let place = self.place(package, test);
        self.tell(&json!({
            "event": "started", "id": id, "parent": above, "name": name, "kind": kind,
            "location": place,
        }));
    }

    fn package(&mut self, package: &str) {
        if !self.packages.contains_key(package) {
            self.packages.insert(package.into(), false);
            self.started(package, "", "suite");
        }
    }

    fn run(&mut self, package: &str, test: &str) {
        self.package(package);
        let key = (package.to_string(), test.to_string());
        if self.running.contains_key(&key) {
            return;
        }
        // The tests around it are told again, as what holds tests.
        let around: Vec<String> = test
            .match_indices('/')
            .map(|(at, _)| test[..at].to_string())
            .collect();
        for name in around {
            let key = (package.to_string(), name);
            if let Some(running) = self.running.get_mut(&key)
                && !running.suite
            {
                running.suite = true;
                self.started(package, &key.1, "suite");
            }
        }
        self.started(package, test, "test");
        self.running.insert(key, Running::default());
    }

    fn finish(&mut self, package: &str, test: &str, status: &str, seconds: f64) {
        let key = (package.to_string(), test.to_string());
        let Some(running) = self.running.remove(&key) else {
            return;
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let millis = (seconds.max(0.0) * 1000.0) as u64;
        let mut event = json!({
            "event": "finished", "id": format!("{package}{NUL}{test}"), "status": status,
            "millis": millis,
        });
        if status != "passed" {
            event["message"] = json!(message(&running.output));
        }
        if status == "failed" {
            event["trace"] = json!(running.output);
            self.packages.insert(package.into(), true);
        }
        self.tell(&event);
    }

    /// The package ended; `build` is what was not built.
    fn end(&mut self, package: &str, failed: bool, build: &str) {
        // Those of a program that ended in the middle.
        let left: Vec<String> = self
            .running
            .keys()
            .filter(|(of, _)| of == package)
            .map(|(_, test)| test.clone())
            .rev()
            .collect();
        for test in left {
            // Of a benchmark only its measure is told, not that it ended.
            let key = (package.to_string(), test.clone());
            let measured = self
                .running
                .get(&key)
                .is_some_and(|running| running.output.contains("ns/op"));
            let status = if failed && !measured {
                "failed"
            } else {
                "passed"
            };
            self.finish(package, &test, status, 0.0);
        }
        if failed && self.packages.get(package) != Some(&true) {
            // No test tells why: it was not built, or ended outside of its tests.
            let key = if build.is_empty() { package } else { build };
            let said = self.said.remove(key).unwrap_or_default();
            self.package(package);
            let id = format!("{package}{NUL}");
            let name = package.rsplit('/').next().unwrap_or(package).to_string();
            let place = self.place(package, "");
            self.tell(&json!({
                "event": "started", "id": id, "parent": package, "name": name, "kind": "test",
                "location": place,
            }));
            let said = said.trim_end();
            self.tell(&json!({
                "event": "finished", "id": id, "status": "failed", "millis": 0,
                "message": message(said), "trace": said,
            }));
        }
        if self.packages.contains_key(package) {
            let status = if failed { "failed" } else { "passed" };
            self.tell(&json!({ "event": "finished", "id": package, "status": status }));
        }
    }

    /// Takes a line of `go test -json`; `package` is that of events that name none.
    pub fn line(&mut self, line: &str, package: &str) {
        let Ok(mut event) = serde_json::from_str::<Event>(line) else {
            self.show(line);
            self.show("\n");
            return;
        };
        if event.package.is_empty() {
            event.package = package.into();
        }
        let Event { package, test, .. } = &event;
        match event.action.as_str() {
            "build-output" => {
                keep(
                    self.said.entry(event.import_path).or_default(),
                    &event.output,
                );
                self.show(&event.output);
            }
            "run" => self.run(package, test),
            "output" => {
                let own = is_frame(&event.output);
                if !own {
                    let key = (package.clone(), test.clone());
                    let kept = match self.running.get_mut(&key) {
                        Some(running) => &mut running.output,
                        None => self.said.entry(package.clone()).or_default(),
                    };
                    keep(kept, &event.output);
                    self.show(&event.output);
                }
            }
            "pass" | "bench" if !test.is_empty() => {
                self.run(package, test);
                self.finish(package, test, "passed", event.elapsed);
            }
            "fail" if !test.is_empty() => {
                self.run(package, test);
                self.finish(package, test, "failed", event.elapsed);
            }
            "skip" if !test.is_empty() => {
                self.run(package, test);
                self.finish(package, test, "skipped", event.elapsed);
            }
            "pass" => self.end(package, false, ""),
            "fail" => self.end(package, true, &event.failed_build),
            _ => {}
        }
    }
}

/// `folder` as the IDE knows it, whose `project` may be reached through a link.
fn known(project: &Path, folder: &Path) -> PathBuf {
    let real =
        |path: &Path| devforge_base::path::canonical(path).unwrap_or_else(|_| path.to_path_buf());
    match real(folder).strip_prefix(real(project)) {
        Ok(inner) if inner.as_os_str().is_empty() => project.to_path_buf(),
        Ok(inner) => project.join(inner),
        Err(_) => folder.to_path_buf(),
    }
}

/// The import paths and folders of `packages`, as `go list` tells from the folder `from`.
pub fn list(go: &Path, from: &Path, project: &Path, packages: &[&str]) -> Vec<(String, PathBuf)> {
    let output = Command::new(go)
        .args(["list", "-e", "-f", "{{.ImportPath}}\t{{.Dir}}"])
        .args(packages)
        .current_dir(from)
        .stderr(Stdio::null())
        .output();
    let text = output.map(|output| output.stdout).unwrap_or_default();
    String::from_utf8_lossy(&text)
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .filter(|(_, folder)| !folder.is_empty())
        .map(|(package, folder)| (package.to_string(), known(project, Path::new(folder))))
        .collect()
}

/// Passes on every line `read` has.
fn follow(read: impl Read, teller: &mut Teller<impl Write>, package: &str) {
    let mut read = BufReader::new(read);
    let mut line = Vec::new();
    while matches!(read.read_until(b'\n', &mut line), Ok(count) if count > 0) {
        let text = String::from_utf8_lossy(&line);
        teller.line(text.trim_end_matches(['\n', '\r']), package);
        line.clear();
    }
}

/// Runs what `args` say (`go|delve PROJECT GO PACKAGES COMMAND ARGUMENT…`); its exit code.
pub fn main(args: &[String]) -> i32 {
    let [mode, project, go, packages, command, args @ ..] = args else {
        eprintln!("devforge-go: too few arguments");
        return 2;
    };
    match run(
        mode,
        Path::new(project),
        Path::new(go),
        packages,
        (command, args),
    ) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{command}: {error}");
            1
        }
    }
}

fn run(
    mode: &str,
    project: &Path,
    go: &Path,
    packages: &str,
    (command, args): (&str, &[String]),
) -> std::io::Result<i32> {
    let mut child = Command::new(command)
        .args(args)
        .stdout(Stdio::piped())
        .spawn()?;
    let wanted: Vec<&str> = packages.split(' ').collect();
    let from = std::env::current_dir()?;
    let folders = list(go, &from, project, &wanted);
    // Delve debugs one package, which its output does not name.
    let package = folders
        .first()
        .map_or_else(|| packages.to_string(), |(package, _)| package.clone());
    let mut teller = Teller::new(std::io::stdout(), folders.into_iter().collect());
    let output = child.stdout.take();
    if mode == DELVE {
        let mut reader = Command::new(go)
            .args(["tool", "test2json", "-t"])
            .stdin(output.map_or_else(Stdio::null, Stdio::from))
            .stdout(Stdio::piped())
            .spawn()?;
        if let Some(events) = reader.stdout.take() {
            follow(events, &mut teller, &package);
        }
        let _ = reader.wait();
    } else if let Some(events) = output {
        follow(events, &mut teller, &package);
    }
    Ok(child.wait()?.code().unwrap_or(1))
}

#[cfg(test)]
#[path = "runner_test.rs"]
mod tests;
