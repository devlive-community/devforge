//! `devforge-php tests PROJECT PHP PHPUNIT ARGUMENT…`: runs PHPUnit and tells the IDE's test
//! tree what it says with `--teamcity`: a line `##teamcity[testStarted name='…' …]` for each.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use devforge_native::tests::{Ended, Tree, known};
use serde_json::Value;

use crate::run::location;

/// The first argument, which has the plugin's program do this.
pub const COMMAND: &str = "tests";

/// The name and the values of a message.
fn message(line: &str) -> Option<(&str, HashMap<&str, String>)> {
    let inner = line.trim().strip_prefix("##teamcity[")?.strip_suffix(']')?;
    let (name, mut rest) = inner.split_once(' ').unwrap_or((inner, ""));
    let mut values = HashMap::new();
    while let Some((key, after)) = rest.split_once("='") {
        let mut value = String::new();
        let mut chars = after.char_indices();
        let end = loop {
            match chars.next()? {
                (at, '\'') => break at + 1,
                (_, '|') => match chars.next()?.1 {
                    'n' => value.push('\n'),
                    'r' => value.push('\r'),
                    '0' => {
                        // `|0x00e9`.
                        let digits: String = chars.by_ref().take(5).map(|(_, c)| c).collect();
                        let code = u32::from_str_radix(digits.trim_start_matches('x'), 16);
                        value.extend(code.ok().and_then(char::from_u32));
                    }
                    c => value.push(c),
                },
                (_, c) => value.push(c),
            }
        };
        values.insert(key.trim(), value);
        rest = &after[end..];
    }
    Some((name, values))
}

#[derive(Debug)]
pub struct Teller<W> {
    tree: Tree<W>,
    project: PathBuf,
    /// The classes under way, and whether a test of theirs failed.
    classes: Vec<(String, bool)>,
    /// The test under way: its id and whether it ended already.
    test: Option<(String, bool)>,
}

impl<W: Write> Teller<W> {
    pub fn new(out: W, project: &Path) -> Self {
        Self {
            tree: Tree::new(out),
            project: project.to_path_buf(),
            classes: Vec::new(),
            test: None,
        }
    }

    /// The class and test of `php_qn:///work/OrderTest.php::\Shop\OrderTest::testTotal`.
    fn place(&self, hint: Option<&String>) -> Option<(String, Value)> {
        let (file, name) = hint?.strip_prefix("php_qn://")?.split_once("::")?;
        let (class, test) = name.split_once("::").unwrap_or((name, ""));
        // `testTotal with data set #0` is written where `testTotal` is.
        let written = test.split(" with data set ").next().unwrap_or(test);
        let path = known(&self.project, Path::new(file));
        Some((name.to_string(), location(&path, class, written)))
    }

    fn end(&mut self, ended: Ended, values: &HashMap<&str, String>) {
        let Some((id, done)) = &mut self.test else {
            return;
        };
        let millis = values.get("duration").and_then(|d| d.parse().ok());
        if ended == Ended::Passed {
            if !*done {
                self.tree.end(id, ended, millis);
            }
            self.test = None;
            return;
        }
        *done = true;
        let said = values.get("message").map(String::as_str);
        let details = values
            .get("details")
            .map(|d| d.trim_end())
            .unwrap_or_default();
        let mut trace = said.unwrap_or_default().to_string();
        if let (Some(expected), Some(actual)) = (values.get("expected"), values.get("actual")) {
            trace.push_str(&format!("\n- {expected}\n+ {actual}"));
        }
        trace.push_str(&format!("\n{details}"));
        let first = said.and_then(|said| said.lines().find(|line| !line.trim().is_empty()));
        self.tree.end_with(id, ended, millis, first, trace.trim());
        if ended == Ended::Failed {
            for class in &mut self.classes {
                class.1 = true;
            }
        }
    }

    pub fn line(&mut self, line: &str) {
        let Some((name, values)) = message(line) else {
            self.tree.show(line);
            return;
        };
        match name {
            "testSuiteStarted" => {
                // Suites of the configuration and of data say nothing of where they are.
                let place = self.place(values.get("locationHint"));
                if let Some((id, place)) = place.filter(|(id, _)| !id.contains("::")) {
                    let name = id.rsplit('\\').next().unwrap_or(&id);
                    self.tree.suite(&id, name, &place);
                    self.classes.push((id.clone(), false));
                }
            }
            "testSuiteFinished" => {
                let ends = values.get("name").is_some_and(|name| {
                    let class = self
                        .classes
                        .last()
                        .map(|(id, _)| id.trim_start_matches('\\'));
                    class == Some(name.trim_start_matches('\\'))
                });
                if let Some((id, failed)) = self.classes.pop_if(|_| ends) {
                    let ended = if failed { Ended::Failed } else { Ended::Passed };
                    self.tree.end(&id, ended, None);
                }
            }
            "testStarted" => {
                let shown = values.get("name").cloned().unwrap_or_default();
                let (id, place) = self
                    .place(values.get("locationHint"))
                    .unwrap_or((shown.clone(), Value::Null));
                let parent = self.classes.last().map(|(id, _)| id.as_str());
                self.tree.test(&id, parent, &shown, &place);
                self.test = Some((id, false));
            }
            "testFailed" => self.end(Ended::Failed, &values),
            "testIgnored" => self.end(Ended::Skipped, &values),
            "testFinished" => self.end(Ended::Passed, &values),
            _ => {}
        }
    }
}

pub fn main(args: &[String]) -> i32 {
    let [project, php, args @ ..] = args else {
        eprintln!("devforge-php: too few arguments");
        return 2;
    };
    match run(Path::new(project), php, args) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{php}: {error}");
            1
        }
    }
}

fn run(project: &Path, php: &str, args: &[String]) -> std::io::Result<i32> {
    let mut child = Command::new(php)
        .args(args)
        .stdout(Stdio::piped())
        .spawn()?;
    let mut teller = Teller::new(std::io::stdout(), project);
    if let Some(output) = child.stdout.take() {
        let mut read = BufReader::new(output);
        let mut line = Vec::new();
        while read.read_until(b'\n', &mut line)? > 0 {
            let text = String::from_utf8_lossy(&line);
            teller.line(text.trim_end_matches(['\n', '\r']));
            line.clear();
        }
    }
    Ok(child.wait()?.code().unwrap_or(1))
}

#[cfg(test)]
#[path = "runner_test.rs"]
mod tests;
