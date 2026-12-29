//! `devforge-csharp tests PROJECT DOTNET test ARGUMENT…`: runs `dotnet test`, shows what it
//! says, and when it is through tells the IDE's test tree of each test in the result it wrote.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use devforge_native::tests::{Ended, Tree};

use crate::debugging::{self, Debugger};
use crate::run::location;

/// The first argument, which has the plugin's program do this.
pub const COMMAND: &str = "tests";

/// A tag of an XML text, or the text between two.
#[derive(Debug, PartialEq, Eq)]
enum Part<'t> {
    Open(&'t str, HashMap<&'t str, String>, bool),
    Close(&'t str),
    Text(String),
}

fn unescaped(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let Some(end) = rest.find(';') else {
            break;
        };
        let code = match &rest[1..end] {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            name => {
                let number = name.strip_prefix('#').unwrap_or_default();
                let code = match number.strip_prefix(['x', 'X']) {
                    Some(digits) => u32::from_str_radix(digits, 16).ok(),
                    None => number.parse().ok(),
                };
                code.and_then(char::from_u32)
            }
        };
        out.push_str(&code.map_or_else(|| rest[..=end].to_string(), |c| c.to_string()));
        rest = &rest[end + 1..];
    }
    out + rest
}

/// The parts of the XML a test run writes; it has no comments and no other surprises.
fn parts(text: &str) -> Vec<Part<'_>> {
    let mut parts = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        if open > 0 {
            parts.push(Part::Text(unescaped(&rest[..open])));
        }
        rest = &rest[open..];
        if let Some(inner) = rest.strip_prefix("<![CDATA[") {
            let end = inner.find("]]>").unwrap_or(inner.len());
            parts.push(Part::Text(inner[..end].to_string()));
            rest = inner.get(end + 3..).unwrap_or_default();
            continue;
        }
        // A `>` in a value does not end the tag.
        let mut quote = None;
        let end = rest.find(|c| {
            match quote {
                Some(q) if c == q => quote = None,
                None if matches!(c, '"' | '\'') => quote = Some(c),
                None if c == '>' => return true,
                _ => {}
            }
            false
        });
        let Some(end) = end else {
            break;
        };
        let tag = &rest[1..end];
        rest = &rest[end + 1..];
        if let Some(name) = tag.strip_prefix('/') {
            parts.push(Part::Close(name.trim()));
            continue;
        }
        let empty = tag.ends_with('/');
        let tag = tag.trim_end_matches('/');
        let (name, mut inner) = tag.split_once(char::is_whitespace).unwrap_or((tag, ""));
        let mut values = HashMap::new();
        while let Some((key, after)) = inner.split_once('=') {
            let after = after.trim_start();
            let Some(quote) = after.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
                break;
            };
            let Some((value, next)) = after[1..].split_once(quote) else {
                break;
            };
            values.insert(key.trim(), unescaped(value));
            inner = next;
        }
        parts.push(Part::Open(name, values, empty));
    }
    parts
}

#[derive(Debug, Default)]
struct Outcome {
    id: String,
    name: String,
    outcome: String,
    duration: String,
    message: String,
    trace: String,
}

/// `00:00:01.2340000`.
fn millis(duration: &str) -> Option<u64> {
    let mut parts = duration.rsplit(':');
    let (whole, part) = parts.next()?.split_once('.').unwrap_or((duration, "0"));
    let seconds: u64 = whole.rsplit(':').next()?.parse().ok()?;
    let part: String = part.chars().chain("000".chars()).take(3).collect();
    let minutes: u64 = parts.next().unwrap_or("0").parse().ok()?;
    let hours: u64 = parts.next().unwrap_or("0").parse().ok()?;
    Some(((hours * 60 + minutes) * 60 + seconds) * 1000 + part.parse::<u64>().ok()?)
}

/// Tells of all tests in the result `text`.
pub fn tell<W: Write>(tree: &mut Tree<W>, project: &Path, text: &str) {
    let mut outcomes: Vec<Outcome> = Vec::new();
    // The class and method of each test.
    let mut methods: HashMap<String, (String, String)> = HashMap::new();
    let mut test = String::new();
    let mut within: Vec<&str> = Vec::new();
    let all = parts(text);
    for part in &all {
        match part {
            Part::Open(name, values, empty) => {
                let value = |key: &str| values.get(key).cloned().unwrap_or_default();
                match *name {
                    "UnitTestResult" => outcomes.push(Outcome {
                        id: value("testId"),
                        name: value("testName"),
                        outcome: value("outcome"),
                        duration: value("duration"),
                        ..Outcome::default()
                    }),
                    "UnitTest" => test = value("id"),
                    "TestMethod" => {
                        methods.insert(test.clone(), (value("className"), value("name")));
                    }
                    _ => {}
                }
                if !empty {
                    within.push(name);
                }
            }
            Part::Close(name) => {
                if within.last() == Some(name) {
                    within.pop();
                }
            }
            Part::Text(text) => {
                let Some(outcome) = outcomes.last_mut() else {
                    continue;
                };
                match within.last() {
                    Some(&"Message") if within.contains(&"ErrorInfo") => {
                        outcome.message.push_str(text);
                    }
                    Some(&"StackTrace") => outcome.trace.push_str(text),
                    _ => {}
                }
            }
        }
    }
    let mut classes: BTreeMap<String, Vec<(String, Outcome)>> = BTreeMap::new();
    for outcome in outcomes {
        let (class, method) = methods.get(&outcome.id).cloned().unwrap_or_default();
        // The class of some is told with its assembly.
        let class = class.split(',').next().unwrap_or_default().to_string();
        classes.entry(class).or_default().push((method, outcome));
    }
    for (class, outcomes) in classes {
        let name = class.rsplit(['.', '+']).next().unwrap_or(&class);
        tree.suite(&class, name, &location(project, &class, ""));
        let mut failed = false;
        for (method, outcome) in outcomes {
            let written = method.split('(').next().unwrap_or(&method);
            let shown = outcome.name.strip_prefix(&format!("{class}."));
            let shown = shown.unwrap_or(&outcome.name);
            // One with a name of its own is still run by that of its method.
            let id = if shown.starts_with(written) {
                format!("{class}::{shown}")
            } else {
                format!("{class}::{written}({shown})")
            };
            tree.test(
                &id,
                Some(&class),
                shown,
                &location(project, &class, written),
            );
            let millis = millis(&outcome.duration);
            let message = outcome.message.trim();
            match outcome.outcome.as_str() {
                "Passed" => tree.end(&id, Ended::Passed, millis),
                "Failed" | "Error" | "Timeout" | "Aborted" => {
                    failed = true;
                    let first = message.lines().next();
                    let trace = format!("{message}\n{}", outcome.trace.trim_end());
                    tree.end_with(&id, Ended::Failed, millis, first, trace.trim());
                }
                _ => {
                    let first = message.lines().next();
                    tree.end_with(&id, Ended::Skipped, millis, first, message);
                }
            }
        }
        let ended = if failed { Ended::Failed } else { Ended::Passed };
        tree.end(&class, ended, None);
    }
}

/// Runs the tests; with a `debugger`, their process waits until it is attached.
pub fn main(args: &[String], debugger: Option<&Debugger>) -> i32 {
    let [project, dotnet, args @ ..] = args else {
        eprintln!("devforge-csharp: too few arguments");
        return 2;
    };
    let results = std::env::temp_dir().join(format!("devforge-tests-{}", std::process::id()));
    let code = run(Path::new(project), dotnet, args, &results, debugger);
    // It holds nothing but the results of this run.
    let _ = std::fs::remove_dir_all(&results);
    code.unwrap_or_else(|error| {
        eprintln!("{dotnet}: {error}");
        1
    })
}

/// The process id in the line that says tests wait for a debugger: `Process Id: 12, Name: dotnet`.
fn waiting(line: &str) -> Option<u32> {
    let (_, rest) = line.split_once("Process Id: ")?;
    let (id, rest) = rest.split_once(',')?;
    id.trim().parse().ok().filter(|_| rest.contains("Name: "))
}

fn run(
    project: &Path,
    dotnet: &str,
    args: &[String],
    results: &Path,
    debugger: Option<&Debugger>,
) -> std::io::Result<i32> {
    std::fs::create_dir(results)?;
    let mut command = Command::new(dotnet);
    if debugger.is_some() {
        // The process of the tests says its id and waits, and does not stop by itself then.
        command.envs([("VSTEST_HOST_DEBUG", "1"), ("VSTEST_DEBUG_NOBP", "1")]);
    }
    let mut child = command
        .args(args)
        .args(["--logger", "trx", "--results-directory"])
        .arg(results)
        .stdout(Stdio::piped())
        .spawn()?;
    let mut tree = Tree::new(std::io::stdout());
    let mut attached = None;
    if let Some(output) = child.stdout.take() {
        let mut read = BufReader::new(output);
        let mut line = Vec::new();
        while read.read_until(b'\n', &mut line)? > 0 {
            let text = String::from_utf8_lossy(&line);
            tree.show(text.trim_end_matches(['\n', '\r']));
            if let (Some(debugger), Some(id)) = (debugger, waiting(&text)) {
                if attached.is_some() {
                    // It would wait for ever: the IDE follows one process.
                    child.kill()?;
                    eprintln!("devforge-csharp: only the tests of one project can be debugged");
                    break;
                }
                let debugger = debugger.clone();
                attached = Some(std::thread::spawn(move || {
                    if let Err(error) = debugging::attach(&debugger, id) {
                        eprintln!("{}: {error}", debugger.program.display());
                    }
                }));
            }
            line.clear();
        }
    }
    let code = child.wait()?.code().unwrap_or(1);
    if let Some(attached) = attached {
        // The debugger tells the IDE that the process ended.
        let _ = attached.join();
    }
    let mut files: Vec<_> = std::fs::read_dir(results)?
        .flatten()
        .map(|e| e.path())
        .collect();
    files.sort();
    for file in files
        .iter()
        .filter(|f| f.extension().is_some_and(|e| e == "trx"))
    {
        tell(&mut tree, project, &std::fs::read_to_string(file)?);
    }
    Ok(code)
}

#[cfg(test)]
#[path = "runner_test.rs"]
mod tests;
