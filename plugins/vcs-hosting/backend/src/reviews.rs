//! Reviews of pull requests: comments on lines of what they change, who approved, approving or
//! asking for changes, and merging, for each service.
//!
//! What a service cannot do is told by [`abilities`]: only GitHub takes a request for changes,
//! Gitee takes no reply to a comment on a line, and GitLab merges in two ways only.

use std::collections::BTreeMap;

use devforge_base::{Error, ParamValue, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::api::{Api, Call, Comment, author, comment, count, text};
use crate::remote::Service;

/// A line of a change, as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Row {
    /// `hunk` (the heading of a part), `same`, `added` or `deleted`.
    pub kind: &'static str,
    /// Its number before and after the change; nothing where it is not.
    pub old: Option<u32>,
    pub new: Option<u32>,
    /// Its place below the first heading, as Gitee counts lines.
    pub position: u32,
    pub text: String,
}

/// The first lines of the two sides that `@@ -3,4 +5,6 @@` names.
fn starts(heading: &str) -> Option<(u32, u32)> {
    let mut words = heading.split_whitespace().skip(1);
    let first = |word: Option<&str>, sign: char| {
        let numbers = word?.strip_prefix(sign)?;
        numbers.split(',').next()?.parse().ok()
    };
    Some((first(words.next(), '-')?, first(words.next(), '+')?))
}

/// The lines of the parts of a unified diff.
pub fn rows(patch: &str) -> Vec<Row> {
    let mut found: Vec<Row> = Vec::new();
    let (mut old, mut new, mut position) = (0, 0, 0);
    for line in patch.lines() {
        if let Some((a, b)) = line.starts_with("@@").then(|| starts(line)).flatten() {
            (old, new) = (a, b);
            if !found.is_empty() {
                position += 1;
            }
            found.push(Row {
                kind: "hunk",
                old: None,
                new: None,
                position,
                text: line.to_string(),
            });
            continue;
        }
        // The names of the file, given by some services, come before the first part.
        if found.is_empty() {
            continue;
        }
        position += 1;
        let (kind, text) = match line.chars().next() {
            Some('+') => ("added", &line[1..]),
            Some('-') => ("deleted", &line[1..]),
            Some(' ') => ("same", &line[1..]),
            // `\ No newline at end of file`.
            Some('\\') => continue,
            _ => ("same", line),
        };
        let row = Row {
            kind,
            old: (kind != "added").then_some(old),
            new: (kind != "deleted").then_some(new),
            position,
            text: text.to_string(),
        };
        old += u32::from(row.old.is_some());
        new += u32::from(row.new.is_some());
        found.push(row);
    }
    found
}

/// Comments on one line, the first and its answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Thread {
    /// What an answer names it by; nothing where the service takes none.
    pub id: Option<String>,
    pub path: String,
    /// The line, in the file as it is with the change or, for a deleted line, as it was; nothing
    /// when the change moved on since.
    pub line: Option<u32>,
    pub old: bool,
    /// The place in the diff, where the service gives only that.
    pub position: Option<u32>,
    pub resolved: bool,
    pub comments: Vec<Comment>,
}

fn items(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

/// A number given as one or as text; nothing for none or 0.
fn number(value: &Value) -> Option<u32> {
    u32::try_from(count(value)).ok().filter(|n| *n > 0)
}

/// The comments on lines of an answer to [`Api::threads`].
pub fn threads(service: Service, answer: &Value) -> Vec<Thread> {
    if service == Service::GitLab {
        return items(answer).iter().filter_map(discussion).collect();
    }
    let mut found: Vec<(u64, Thread)> = Vec::new();
    for item in items(answer) {
        let path = text(item, &["path"]);
        if path.is_empty() {
            continue;
        }
        let answers = count(&item["in_reply_to_id"]);
        let to = found
            .iter_mut()
            .find(|(id, _)| answers != 0 && *id == answers);
        if let Some((_, thread)) = to {
            thread.comments.push(comment(service, item));
            continue;
        }
        let id = count(&item["id"]);
        let github = service == Service::GitHub;
        let thread = Thread {
            id: github.then(|| id.to_string()),
            path,
            line: number(&item[if github { "line" } else { "new_line" }]),
            old: item["side"] == "LEFT",
            position: if github {
                None
            } else {
                number(&item["position"])
            },
            resolved: item["resolved"] == true,
            comments: vec![comment(service, item)],
        };
        found.push((id, thread));
    }
    found.into_iter().map(|(_, thread)| thread).collect()
}

/// A GitLab discussion, when it is about a line.
fn discussion(value: &Value) -> Option<Thread> {
    let notes = items(&value["notes"]);
    let first = notes.iter().find(|note| note["position"].is_object())?;
    let at = &first["position"];
    let (new, old) = (number(&at["new_line"]), number(&at["old_line"]));
    let path = text(
        at,
        &[if new.is_some() {
            "new_path"
        } else {
            "old_path"
        }],
    );
    Some(Thread {
        id: Some(text(value, &["id"])),
        path,
        line: new.or(old),
        old: new.is_none(),
        position: None,
        resolved: first["resolved"] == true,
        comments: notes
            .iter()
            .filter(|note| note["system"] != true)
            .map(|note| comment(Service::GitLab, note))
            .collect(),
    })
}

/// What someone said of the pull request as a whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Opinion {
    pub author: String,
    pub approved: bool,
}

/// The latest opinion of each reviewer, from an answer to [`Api::opinions`].
pub fn opinions(service: Service, answer: &Value) -> Vec<Opinion> {
    let approved = |author: String| Opinion {
        author,
        approved: true,
    };
    match service {
        Service::GitHub => {
            let mut latest: BTreeMap<String, bool> = BTreeMap::new();
            for review in items(answer) {
                let who = author(service, review);
                match review["state"].as_str() {
                    Some("APPROVED") => latest.insert(who, true),
                    Some("CHANGES_REQUESTED") => latest.insert(who, false),
                    Some("DISMISSED") => latest.remove(&who),
                    // Only commented: what they said before stands.
                    _ => None,
                };
            }
            let opinion = |(author, approved)| Opinion { author, approved };
            latest.into_iter().map(opinion).collect()
        }
        Service::GitLab => items(&answer["approved_by"])
            .iter()
            .map(|by| approved(text(by, &["user", "username"])))
            .collect(),
        Service::Gitee => items(&answer["assignees"])
            .iter()
            .filter(|who| who["accept"] == true)
            .map(|who| approved(text(who, &["login"])))
            .collect(),
    }
}

/// What can be done with `service`'s pull requests.
pub fn abilities(service: Service) -> Value {
    let merge: &[&str] = match service {
        Service::GitLab => &["merge", "squash"],
        _ => &["merge", "squash", "rebase"],
    };
    json!({ "requestChanges": service == Service::GitHub, "merge": merge })
}

/// The commits a comment on a line is about: those the window showed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Refs {
    pub head: String,
    /// GitLab wants these two as well.
    pub base: String,
    pub start: String,
}

/// The commits of a pull request's own answer.
pub fn refs(service: Service, pull: &Value) -> Refs {
    if service == Service::GitLab {
        let of = |key: &str| text(pull, &["diff_refs", key]);
        return Refs {
            head: of("head_sha"),
            base: of("base_sha"),
            start: of("start_sha"),
        };
    }
    Refs {
        head: text(pull, &["head", "sha"]),
        base: text(pull, &["base", "sha"]),
        start: String::new(),
    }
}

/// The line a comment is written on.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Place {
    pub path: String,
    pub previous: Option<String>,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub position: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Verdict {
    Approve,
    RequestChanges,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Method {
    Merge,
    Squash,
    Rebase,
}

impl Api {
    /// The comments on lines, oldest first.
    pub fn threads(&self, project: &str, number: u64) -> Call {
        let pull = self.pull_url(project, number);
        let url = match self.service {
            Service::GitHub => format!("{pull}/comments?per_page=100"),
            Service::GitLab => format!("{pull}/discussions?per_page=100"),
            Service::Gitee => format!("{pull}/comments?comment_type=diff_comment&per_page=100"),
        };
        self.call("GET", url, None)
    }

    /// Who approved. Gitee tells it with the pull request itself.
    pub fn opinions(&self, project: &str, number: u64) -> Call {
        let pull = self.pull_url(project, number);
        let url = match self.service {
            Service::GitHub => format!("{pull}/reviews?per_page=100"),
            Service::GitLab => format!("{pull}/approvals"),
            Service::Gitee => pull,
        };
        self.call("GET", url, None)
    }

    /// Adds `body` to the line at `place` of the change up to `refs`.
    pub fn line_comment(
        &self,
        project: &str,
        number: u64,
        refs: &Refs,
        place: &Place,
        body: &str,
    ) -> Call {
        let pull = self.pull_url(project, number);
        let (tail, sent) = match self.service {
            Service::GitHub => {
                let side = if place.new.is_some() { "RIGHT" } else { "LEFT" };
                let line = place.new.or(place.old);
                let sent = json!({
                    "body": body, "commit_id": refs.head, "path": place.path,
                    "line": line, "side": side,
                });
                ("comments", sent)
            }
            Service::GitLab => {
                let mut position = json!({
                    "position_type": "text",
                    "base_sha": refs.base, "start_sha": refs.start, "head_sha": refs.head,
                    "old_path": place.previous.as_ref().unwrap_or(&place.path),
                    "new_path": place.path,
                });
                // Both for a line that did not change, else the side it is on.
                for (key, line) in [("old_line", place.old), ("new_line", place.new)] {
                    if let Some(line) = line {
                        position[key] = json!(line);
                    }
                }
                ("discussions", json!({ "body": body, "position": position }))
            }
            Service::Gitee => {
                let sent = json!({
                    "body": body, "commit_id": refs.head, "path": place.path,
                    "position": place.position,
                });
                ("comments", sent)
            }
        };
        self.call("POST", format!("{pull}/{tail}"), Some(sent))
    }

    /// Answers the comments `thread`. Errors: `vcs-hosting.reply-unsupported`.
    pub fn reply(&self, project: &str, number: u64, thread: &str, body: &str) -> Result<Call> {
        // It becomes part of the address.
        if thread.is_empty() || !thread.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(Error::new("vcs-hosting.reply-unsupported"));
        }
        let pull = self.pull_url(project, number);
        let url = match self.service {
            Service::GitHub => format!("{pull}/comments/{thread}/replies"),
            Service::GitLab => format!("{pull}/discussions/{thread}/notes"),
            Service::Gitee => return Err(Error::new("vcs-hosting.reply-unsupported")),
        };
        Ok(self.call("POST", url, Some(json!({ "body": body }))))
    }

    /// The requests that say `verdict` of the commit `head`, with `body` if there is any.
    /// Errors: `vcs-hosting.verdict-unsupported`.
    pub fn verdict(
        &self,
        project: &str,
        number: u64,
        verdict: Verdict,
        head: &str,
        body: &str,
    ) -> Result<Vec<Call>> {
        let pull = self.pull_url(project, number);
        if self.service == Service::GitHub {
            let event = match verdict {
                Verdict::Approve => "APPROVE",
                Verdict::RequestChanges => "REQUEST_CHANGES",
            };
            let sent = json!({ "event": event, "body": body, "commit_id": head });
            return Ok(vec![self.call(
                "POST",
                format!("{pull}/reviews"),
                Some(sent),
            )]);
        }
        if verdict == Verdict::RequestChanges {
            return Err(Error::new("vcs-hosting.verdict-unsupported"));
        }
        let approve = if self.service == Service::GitLab {
            // Refused when there are newer commits than those the user looked at.
            self.call(
                "POST",
                format!("{pull}/approve"),
                Some(json!({ "sha": head })),
            )
        } else {
            self.call(
                "POST",
                format!("{pull}/review"),
                Some(json!({ "force": false })),
            )
        };
        let mut calls = vec![approve];
        if !body.trim().is_empty() {
            calls.push(self.comment(project, number, body));
        }
        Ok(calls)
    }

    /// Merges the commits up to `head`; newer ones make GitHub and GitLab refuse.
    pub fn merge(&self, project: &str, number: u64, method: Method, head: &str) -> Call {
        let name = match method {
            Method::Merge => "merge",
            Method::Squash => "squash",
            Method::Rebase => "rebase",
        };
        let sent = match self.service {
            Service::GitHub => json!({ "merge_method": name, "sha": head }),
            Service::GitLab => json!({ "squash": method == Method::Squash, "sha": head }),
            Service::Gitee => json!({ "merge_method": name }),
        };
        let url = format!("{}/merge", self.pull_url(project, number));
        self.call("PUT", url, Some(sent))
    }
}

/// `error` of a merge: what the service says against it, told as that.
pub fn merge_refusal(error: Error) -> Error {
    let text = |name: &str| match error.param(name) {
        Some(ParamValue::Text(text)) => text.clone(),
        _ => String::new(),
    };
    match text("status").as_str() {
        "400" | "405" | "406" | "409" | "422" => {
            Error::new("vcs-hosting.not-mergeable").with("message", text("message"))
        }
        _ => error,
    }
}

#[cfg(test)]
#[path = "reviews_test.rs"]
mod tests;
