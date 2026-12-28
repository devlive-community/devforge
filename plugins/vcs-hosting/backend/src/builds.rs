//! What GitHub Actions and GitLab CI run for a project: its builds (workflow runs, pipelines),
//! the jobs of one, a job's log, and starting the failed ones again or stopping a build.
//! Gitee has no such API (`vcs-hosting.builds-unsupported`).

use std::collections::BTreeMap;

use devforge_base::{Error, Result};
use serde::Serialize;
use serde_json::Value;

use crate::api::{Api, Call};
use crate::places::Place;
use crate::remote::{Service, encode};

/// The most lines of a log the window shows: its end, where a failure is.
const MAX_LINES: usize = 5000;

/// A workflow run or a pipeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Build {
    pub id: String,
    /// The workflow's name; empty for a pipeline without one.
    pub name: String,
    /// What it runs for, such as the commit's first line; empty when the service does not say.
    pub title: String,
    pub number: u64,
    pub branch: String,
    pub revision: String,
    /// Why it started, in the service's words (`push`, `schedule`).
    pub event: String,
    pub state: &'static str,
    pub url: String,
    pub created: String,
    pub updated: String,
}

/// What builds are asked for.
#[derive(Debug, Clone, Copy)]
pub enum Of<'a> {
    Branch(&'a str),
    Revision(&'a str),
}

/// How the builds of one commit went: together as their most telling state, and each one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Checks {
    pub state: &'static str,
    pub builds: Vec<Build>,
}

/// One job of a build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: String,
    pub name: String,
    /// GitLab's stage; empty on GitHub.
    pub stage: String,
    pub state: &'static str,
    pub started: String,
    pub ended: String,
    pub url: String,
    /// The step that failed, where the service names steps.
    pub failed_step: String,
}

/// A line of a log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Line {
    pub text: String,
    /// `error`, `warning`, `group` (the heading of what follows) or empty.
    pub kind: &'static str,
    /// The files of the project it names.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<Place>,
}

fn line(text: impl Into<String>, kind: &'static str) -> Line {
    Line {
        text: text.into(),
        kind,
        places: Vec::new(),
    }
}

/// The service's words for a state as `queued`, `running`, `success`, `failed`, `cancelled`,
/// `skipped` or `waiting` (for somebody to allow or start it).
fn state(service: Service, value: &Value) -> &'static str {
    let status = value["status"].as_str().unwrap_or_default();
    let word = match (service, status) {
        (Service::GitHub, "completed") => value["conclusion"].as_str().unwrap_or_default(),
        _ => status,
    };
    match word {
        "success" | "neutral" => "success",
        "failure" | "failed" | "timed_out" | "startup_failure" => "failed",
        "cancelled" | "canceled" | "canceling" | "stale" => "cancelled",
        "skipped" => "skipped",
        "in_progress" | "running" => "running",
        "waiting" | "action_required" | "manual" | "scheduled" => "waiting",
        _ => "queued",
    }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

fn id(value: &Value) -> String {
    value["id"]
        .as_u64()
        .map(|n| n.to_string())
        .unwrap_or_default()
}

/// `id` when it is one of the services' ids: digits only, as it goes into an address.
pub fn checked(id: &str) -> Result<&str> {
    if !id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit()) {
        Ok(id)
    } else {
        Err(Error::new("vcs-hosting.build-invalid").with("id", id))
    }
}

impl Api {
    /// The address of the project's builds in the API, for the services that have any.
    fn builds_url(&self, project: &str) -> Result<String> {
        match self.service {
            Service::GitHub => Ok(format!("{}/actions", self.project(project))),
            Service::GitLab => Ok(self.project(project)),
            Service::Gitee => Err(Error::new("vcs-hosting.builds-unsupported")),
        }
    }

    /// The project's newest builds, only those `of` a branch or a commit when given.
    pub fn builds(&self, project: &str, of: Option<Of>) -> Result<Call> {
        let at = self.builds_url(project)?;
        let (list, branch, revision) = match self.service {
            Service::GitLab => ("pipelines", "ref", "sha"),
            _ => ("runs", "branch", "head_sha"),
        };
        let only = match of {
            Some(Of::Branch(name)) => format!("&{branch}={}", encode(name)),
            Some(Of::Revision(hash)) => format!("&{revision}={}", encode(hash)),
            None => String::new(),
        };
        Ok(self.call("GET", format!("{at}/{list}?per_page=100{only}"), None))
    }

    fn build_url(&self, project: &str, build: &str) -> Result<String> {
        let at = self.builds_url(project)?;
        let build = checked(build)?;
        Ok(match self.service {
            Service::GitLab => format!("{at}/pipelines/{build}"),
            _ => format!("{at}/runs/{build}"),
        })
    }

    pub fn build(&self, project: &str, build: &str) -> Result<Call> {
        Ok(self.call("GET", self.build_url(project, build)?, None))
    }

    pub fn jobs(&self, project: &str, build: &str) -> Result<Call> {
        let at = self.build_url(project, build)?;
        Ok(self.call("GET", format!("{at}/jobs?per_page=100"), None))
    }

    /// A job's log, as text; GitHub gives it only to users who have signed in.
    pub fn log(&self, project: &str, job: &str) -> Result<Call> {
        let at = self.builds_url(project)?;
        let job = checked(job)?;
        let what = match self.service {
            Service::GitLab => "trace",
            _ => "logs",
        };
        Ok(self.call("GET", format!("{at}/jobs/{job}/{what}"), None))
    }

    /// Runs the failed jobs of a build again.
    pub fn run_again(&self, project: &str, build: &str) -> Result<Call> {
        let at = self.build_url(project, build)?;
        let how = match self.service {
            Service::GitLab => "retry",
            _ => "rerun-failed-jobs",
        };
        Ok(self.call("POST", format!("{at}/{how}"), None))
    }

    pub fn stop_build(&self, project: &str, build: &str) -> Result<Call> {
        let at = self.build_url(project, build)?;
        Ok(self.call("POST", format!("{at}/cancel"), None))
    }
}

/// One build of the service's answer.
pub fn build(service: Service, value: &Value) -> Build {
    match service {
        Service::GitLab => Build {
            id: id(value),
            name: text(&value["name"]),
            title: String::new(),
            number: value["iid"].as_u64().or(value["id"].as_u64()).unwrap_or(0),
            branch: text(&value["ref"]),
            revision: text(&value["sha"]),
            event: text(&value["source"]),
            state: state(service, value),
            url: text(&value["web_url"]),
            created: text(&value["created_at"]),
            updated: text(&value["updated_at"]),
        },
        _ => Build {
            id: id(value),
            name: text(&value["name"]),
            title: text(&value["display_title"]),
            number: value["run_number"].as_u64().unwrap_or(0),
            branch: text(&value["head_branch"]),
            revision: text(&value["head_sha"]),
            event: text(&value["event"]),
            state: state(service, value),
            url: text(&value["html_url"]),
            created: text(&value["created_at"]),
            updated: text(&value["updated_at"]),
        },
    }
}

/// The list in `answer`, which GitHub wraps under `key`.
fn list<'a>(answer: &'a Value, key: &str) -> &'a [Value] {
    answer
        .as_array()
        .or_else(|| answer[key].as_array())
        .map(Vec::as_slice)
        .unwrap_or_default()
}

pub fn builds(service: Service, answer: &Value) -> Vec<Build> {
    list(answer, "workflow_runs")
        .iter()
        .map(|value| build(service, value))
        .collect()
}

/// The builds of each commit among `builds`, newest first; of one that ran more than once for
/// the same reason only the last counts.
pub fn checks(builds: Vec<Build>) -> BTreeMap<String, Checks> {
    let mut found: BTreeMap<String, Checks> = BTreeMap::new();
    for build in builds {
        let of = found
            .entry(build.revision.clone())
            .or_insert_with(|| Checks {
                state: "skipped",
                builds: Vec::new(),
            });
        let again = |b: &Build| b.name == build.name && b.event == build.event;
        if !of.builds.iter().any(again) {
            of.builds.push(build);
        }
    }
    const TELLING: &[&str] = &[
        "failed",
        "running",
        "queued",
        "waiting",
        "cancelled",
        "success",
        "skipped",
    ];
    for of in found.values_mut() {
        let is = |state: &&&str| of.builds.iter().any(|b| b.state == **state);
        of.state = TELLING.iter().find(is).copied().unwrap_or("skipped");
    }
    found
}

/// The jobs in the order they run.
pub fn jobs(service: Service, answer: &Value) -> Vec<Job> {
    let mut found: Vec<Job> = list(answer, "jobs")
        .iter()
        .map(|value| Job {
            id: id(value),
            name: text(&value["name"]),
            stage: text(&value["stage"]),
            state: state(service, value),
            started: text(&value["started_at"]),
            ended: match service {
                Service::GitLab => text(&value["finished_at"]),
                _ => text(&value["completed_at"]),
            },
            url: match service {
                Service::GitLab => text(&value["web_url"]),
                _ => text(&value["html_url"]),
            },
            failed_step: list(&value["steps"], "")
                .iter()
                .find(|step| state(Service::GitHub, step) == "failed")
                .map(|step| text(&step["name"]))
                .unwrap_or_default(),
        })
        .collect();
    // GitLab answers the newest first.
    if service == Service::GitLab {
        found.reverse();
    }
    found
}

/// `line` without terminal sequences (colors, erasing) and what a carriage return overwrote.
fn plain(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => {
                if chars.peek() == Some(&'[') {
                    chars.next();
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
            }
            // The end of a line on Windows keeps it.
            '\r' if chars.peek().is_some() => out.clear(),
            '\r' => {}
            c => out.push(c),
        }
    }
    out
}

/// `line` without the time GitHub puts before each (`2026-12-28T08:00:00.1234567Z `).
fn untimed(line: &str) -> &str {
    let line = line.trim_start_matches('\u{feff}');
    match line.split_once(' ') {
        Some((time, rest)) if is_time(time) => rest,
        None if is_time(line) => "",
        _ => line,
    }
}

fn is_time(word: &str) -> bool {
    let bytes = word.as_bytes();
    (20..=30).contains(&bytes.len())
        && bytes[4] == b'-'
        && bytes[10] == b'T'
        && bytes[bytes.len() - 1] == b'Z'
}

/// The name of the GitLab section that starts on `line`
/// (`section_start:<time>:<name>[options]`), or an empty one where it ends.
fn section(line: &str) -> Option<&str> {
    if line.starts_with("section_end:") {
        return Some("");
    }
    let rest = line.strip_prefix("section_start:")?;
    let name = rest.split_once(':')?.1;
    let end = name.find(['\r', '[', '\u{1b}']).unwrap_or(name.len());
    Some(&name[..end])
}

/// The end of a job's log in lines for the window, and whether something before is left out.
pub fn lines(service: Service, log: &str) -> (Vec<Line>, bool) {
    let mut found: Vec<Line> = Vec::new();
    for raw in log.lines() {
        let line = match service {
            Service::GitHub => untimed(raw),
            _ => raw,
        };
        let shown = plain(line);
        if let Some(name) = section(line) {
            // What follows on the line heads the section; its own name when nothing does.
            let heading = match shown.trim() {
                "" => name.replace('_', " "),
                _ if shown.starts_with("section_") => name.replace('_', " "),
                heading => heading.to_string(),
            };
            if !name.is_empty() {
                found.push(self::line(heading, "group"));
            } else if !shown.trim().is_empty() && !shown.starts_with("section_") {
                found.push(self::line(shown, ""));
            }
            continue;
        }
        let marks = [
            ("##[error]", "error"),
            ("##[warning]", "warning"),
            ("##[group]", "group"),
            ("##[command]", ""),
        ];
        if shown.starts_with("##[endgroup]") {
            continue;
        }
        let marked = marks
            .iter()
            .find_map(|(mark, kind)| shown.strip_prefix(mark).map(|rest| (rest, *kind)));
        let (text, kind) = match marked {
            Some((rest, kind)) => (rest.to_string(), kind),
            None if shown.starts_with("ERROR: ") => (shown, "error"),
            None => (shown, ""),
        };
        found.push(self::line(text, kind));
    }
    let cut = found.len().saturating_sub(MAX_LINES);
    found.drain(..cut);
    (found, cut > 0)
}

#[cfg(test)]
#[path = "builds_test.rs"]
mod tests;
