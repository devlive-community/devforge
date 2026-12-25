//! The issues of a hosted project: the requests that list and read them and comment on them,
//! and the answers read into one shape for every service.
//!
//! An issue's number is text: Gitee numbers its issues with letters (`I1ABC2`).

use devforge_base::{Error, Result};
use serde::Serialize;
use serde_json::{Value, json};

use crate::api::{Api, Call, State, author, count, text};
use crate::remote::{Service, encode};

/// The longest name proposed for a branch.
const LONGEST_BRANCH: usize = 60;

/// An issue as every service's is shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Issue {
    pub number: String,
    pub title: String,
    pub author: String,
    pub assignees: Vec<String>,
    pub labels: Vec<String>,
    /// `open`, `progressing` (Gitee) or `closed`.
    pub state: String,
    pub url: String,
    pub created: String,
    pub updated: String,
    pub body: String,
    /// The name proposed for a branch to work on it.
    pub branch: String,
}

/// `number` when it can be an issue's.
pub fn checked(number: &str) -> Result<&str> {
    let right =
        (1..=20).contains(&number.len()) && number.bytes().all(|b| b.is_ascii_alphanumeric());
    right
        .then_some(number)
        .ok_or_else(|| Error::new("vcs-hosting.issue-invalid").with("number", number))
}

impl Api {
    /// The project's issues, newest change first, or only those assigned to `assignee`; every
    /// request is part of the answer.
    pub fn issues(&self, project: &str, state: State, assignee: Option<&str>) -> Vec<Call> {
        let states: &[&str] = match (self.service, state) {
            (Service::GitLab, State::Open) => &["opened"],
            // Gitee's issues being worked on are not among its open ones.
            (Service::Gitee, State::Open) => &["open", "progressing"],
            (_, State::Open) => &["open"],
            (_, State::All) => &["all"],
        };
        let order = match self.service {
            Service::GitLab => "order_by=updated_at",
            _ => "sort=updated&direction=desc",
        };
        let of = match (assignee, self.service) {
            (None, _) => String::new(),
            (Some(login), Service::GitLab) => format!("&assignee_username={}", encode(login)),
            (Some(login), _) => format!("&assignee={}", encode(login)),
        };
        let project = self.project(project);
        states
            .iter()
            .map(|state| {
                let url = format!("{project}/issues?state={state}&{order}&per_page=100{of}");
                self.call("GET", url, None)
            })
            .collect()
    }

    fn issue_url(&self, project: &str, number: &str) -> String {
        format!("{}/issues/{number}", self.project(project))
    }

    /// One issue.
    pub fn issue(&self, project: &str, number: &str) -> Call {
        self.call("GET", self.issue_url(project, number), None)
    }

    fn issue_talk(&self, project: &str, number: &str) -> String {
        let kind = match self.service {
            Service::GitLab => "notes",
            _ => "comments",
        };
        format!("{}/{kind}", self.issue_url(project, number))
    }

    /// The conversation of an issue, oldest first.
    pub fn issue_comments(&self, project: &str, number: &str) -> Call {
        let order = match self.service {
            Service::GitLab => "sort=asc&order_by=created_at&",
            _ => "",
        };
        let url = format!("{}?{order}per_page=100", self.issue_talk(project, number));
        self.call("GET", url, None)
    }

    /// Adds `body` to the conversation of an issue.
    pub fn issue_comment(&self, project: &str, number: &str, body: &str) -> Call {
        let url = self.issue_talk(project, number);
        self.call("POST", url, Some(json!({ "body": body })))
    }

    /// The page that starts an issue.
    pub fn new_issue_page(&self, project: &str) -> String {
        let page = match self.service {
            Service::GitLab => "-/issues/new",
            _ => "issues/new",
        };
        format!("{}/{page}", self.project_page(project))
    }
}

/// The name proposed for a branch to work on issue `number`: its title's words, those of them
/// a branch can be named with everywhere.
fn branch_for(number: &str, title: &str) -> String {
    let mut name = format!("issue/{number}");
    let words = title
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty());
    for word in words {
        if name.len() + 1 + word.len() > LONGEST_BRANCH {
            break;
        }
        name.push('-');
        name.push_str(&word.to_ascii_lowercase());
    }
    name
}

/// One issue from its service's JSON.
pub fn issue(service: Service, value: &Value) -> Issue {
    let gitlab = service == Service::GitLab;
    let number = &value[if gitlab { "iid" } else { "number" }];
    let number = match number.as_str() {
        Some(number) => number.to_string(),
        None => count(number).to_string(),
    };
    let login = if gitlab { "username" } else { "login" };
    let list = |key: &str| value[key].as_array().map(Vec::as_slice).unwrap_or_default();
    let mut assignees: Vec<String> = list("assignees")
        .iter()
        .map(|user| text(user, &[login]))
        .collect();
    if assignees.is_empty() {
        assignees.push(text(value, &["assignee", login]));
    }
    assignees.retain(|name| !name.is_empty());
    let labels = list("labels").iter().filter_map(|label| {
        let name = label.as_str().or_else(|| label["name"].as_str())?;
        Some(name.to_string())
    });
    let title = text(value, &["title"]);
    Issue {
        author: author(service, value),
        assignees,
        labels: labels.collect(),
        state: match text(value, &["state"]).as_str() {
            "open" | "opened" | "reopened" => "open",
            "progressing" => "progressing",
            _ => "closed",
        }
        .to_string(),
        url: text(value, &[if gitlab { "web_url" } else { "html_url" }]),
        created: text(value, &["created_at"]),
        updated: text(value, &["updated_at"]),
        body: text(value, &[if gitlab { "description" } else { "body" }]),
        branch: branch_for(&number, &title),
        number,
        title,
    }
}

/// The issues of a list answer; GitHub lists pull requests among them.
pub fn issues(service: Service, value: &Value) -> Vec<Issue> {
    let items = value.as_array().map(Vec::as_slice).unwrap_or_default();
    items
        .iter()
        .filter(|item| service != Service::GitHub || item.get("pull_request").is_none())
        .map(|item| issue(service, item))
        .collect()
}

#[cfg(test)]
#[path = "issues_test.rs"]
mod tests;
