//! The hosting services' web APIs: the requests that list and read pull requests (merge
//! requests on GitLab), comment on them and name their user, and the answers read into one
//! shape for every service.
//!
//! GitHub (`api.github.com`) and GitLab (`<address>/api/v4`, gitlab.com or the user's own)
//! with a bearer token, and Gitee (`gitee.com/api/v5`) with an `access_token` parameter. Without a token, public projects are still read, within the services' limits.

use devforge_base::Error;
use serde::Serialize;
use serde_json::{Value, json};

use crate::remote::{Service, encode};

/// A request to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
}

impl Call {
    /// The call for the page `page` of the list this one asks for, from 1.
    #[must_use]
    pub fn page(mut self, page: u32) -> Self {
        if page > 1 {
            let join = if self.url.contains('?') { '&' } else { '?' };
            self.url = format!("{}{join}page={page}", self.url);
        }
        self
    }
}

/// How many pull requests a page lists, and how many of anything else.
pub const PULLS_A_PAGE: usize = 50;
pub const ITEMS_A_PAGE: usize = 100;

/// Which pull requests to list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Open,
    All,
}

/// A pull request to open, between branches of one project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPull {
    pub title: String,
    pub body: String,
    pub head: String,
    pub base: String,
    pub draft: bool,
}

/// A service's API for one host, with the user's token there if they gave one.
#[derive(Debug, Clone)]
pub struct Api {
    pub service: Service,
    /// The service's web address, without a trailing slash (`https://github.com`).
    pub web: String,
    token: Option<String>,
}

impl Api {
    /// `service` at `host`; `gitlab` is the address of the user's own GitLab, used when the
    /// host is its host.
    pub fn new(service: Service, host: &str, gitlab: Option<&str>, token: Option<String>) -> Self {
        let web = match (service, gitlab) {
            (Service::GitLab, Some(own))
                if crate::remote::host_of(own).as_deref() == Some(host) =>
            {
                own.trim().trim_end_matches('/').to_string()
            }
            _ => format!("https://{host}"),
        };
        Self {
            service,
            web,
            token: token.filter(|t| !t.trim().is_empty()),
        }
    }

    /// Whether requests carry the user's token.
    pub fn signed_in(&self) -> bool {
        self.token.is_some()
    }

    pub(crate) fn base(&self) -> String {
        match self.service {
            Service::GitHub => "https://api.github.com".to_string(),
            Service::GitLab => format!("{}/api/v4", self.web),
            Service::Gitee => format!("{}/api/v5", self.web),
        }
    }

    /// The project's own address in the API.
    pub(crate) fn project(&self, project: &str) -> String {
        match self.service {
            Service::GitLab => format!("{}/projects/{}", self.base(), encode(project)),
            _ => format!("{}/repos/{project}", self.base()),
        }
    }

    pub(crate) fn call(&self, method: &'static str, url: String, body: Option<Value>) -> Call {
        let mut headers = vec![("Accept".to_string(), "application/json".to_string())];
        let mut url = url;
        match (&self.token, self.service) {
            (Some(token), Service::GitHub) => {
                headers[0].1 = "application/vnd.github+json".to_string();
                headers.push(("Authorization".into(), format!("Bearer {token}")));
            }
            // Personal tokens and those of a sign-in alike.
            (Some(token), Service::GitLab) => {
                headers.push(("Authorization".into(), format!("Bearer {token}")))
            }
            (Some(token), Service::Gitee) => {
                let join = if url.contains('?') { '&' } else { '?' };
                url = format!("{url}{join}access_token={}", encode(token));
            }
            (None, Service::GitHub) => headers[0].1 = "application/vnd.github+json".to_string(),
            (None, _) => {}
        }
        if body.is_some() {
            headers.push(("Content-Type".into(), "application/json".into()));
        }
        Call {
            method,
            url,
            headers,
            body: body.map(|b| b.to_string()),
        }
    }

    /// The user the token belongs to.
    pub fn user(&self) -> Call {
        self.call("GET", format!("{}/user", self.base()), None)
    }

    /// The project's pull requests, newest change first.
    pub fn pulls(&self, project: &str, state: State) -> Call {
        let url = match (self.service, state) {
            (Service::GitLab, State::Open) => {
                "merge_requests?state=opened&order_by=updated_at&per_page=50"
            }
            (Service::GitLab, State::All) => {
                "merge_requests?state=all&order_by=updated_at&per_page=50"
            }
            (_, State::Open) => "pulls?state=open&sort=updated&direction=desc&per_page=50",
            (_, State::All) => "pulls?state=all&sort=updated&direction=desc&per_page=50",
        };
        self.call("GET", format!("{}/{url}", self.project(project)), None)
    }

    pub(crate) fn pull_url(&self, project: &str, number: u64) -> String {
        match self.service {
            Service::GitLab => format!("{}/merge_requests/{number}", self.project(project)),
            _ => format!("{}/pulls/{number}", self.project(project)),
        }
    }

    /// One pull request.
    pub fn pull(&self, project: &str, number: u64) -> Call {
        self.call("GET", self.pull_url(project, number), None)
    }

    /// The files a pull request changes.
    pub fn files(&self, project: &str, number: u64) -> Call {
        let tail = match self.service {
            Service::GitLab => "diffs?per_page=100",
            _ => "files?per_page=100",
        };
        self.call(
            "GET",
            format!("{}/{tail}", self.pull_url(project, number)),
            None,
        )
    }

    /// The conversation of a pull request, oldest first.
    pub fn comments(&self, project: &str, number: u64) -> Call {
        let url = match self.service {
            Service::GitHub => format!(
                "{}/issues/{number}/comments?per_page=100",
                self.project(project)
            ),
            Service::GitLab => format!(
                "{}/notes?sort=asc&order_by=created_at&per_page=100",
                self.pull_url(project, number)
            ),
            Service::Gitee => format!("{}/comments?per_page=100", self.pull_url(project, number)),
        };
        self.call("GET", url, None)
    }

    /// Adds `body` to the conversation of a pull request.
    pub fn comment(&self, project: &str, number: u64, body: &str) -> Call {
        let url = match self.service {
            Service::GitHub => format!("{}/issues/{number}/comments", self.project(project)),
            Service::GitLab => format!("{}/notes", self.pull_url(project, number)),
            Service::Gitee => format!("{}/comments", self.pull_url(project, number)),
        };
        self.call("POST", url, Some(json!({ "body": body })))
    }

    /// The project itself, which names its default branch.
    pub fn about(&self, project: &str) -> Call {
        self.call("GET", self.project(project), None)
    }

    /// Opens a pull request.
    pub fn create_pull(&self, project: &str, new: &NewPull) -> Call {
        let project = self.project(project);
        match self.service {
            Service::GitLab => {
                // A draft is told by its title there.
                let title = if new.draft {
                    format!("Draft: {}", new.title)
                } else {
                    new.title.clone()
                };
                let body = json!({
                    "title": title, "description": new.body,
                    "source_branch": new.head, "target_branch": new.base,
                });
                self.call("POST", format!("{project}/merge_requests"), Some(body))
            }
            _ => {
                let body = json!({
                    "title": new.title, "body": new.body,
                    "head": new.head, "base": new.base, "draft": new.draft,
                });
                self.call("POST", format!("{project}/pulls"), Some(body))
            }
        }
    }

    /// The ref the remote keeps a pull request's commits under.
    pub fn head_ref(&self, number: u64) -> String {
        match self.service {
            Service::GitLab => format!("refs/merge-requests/{number}/head"),
            _ => format!("refs/pull/{number}/head"),
        }
    }

    /// The local branch a pull request is checked out as.
    pub fn branch(&self, number: u64) -> String {
        match self.service {
            Service::GitLab => format!("mr/{number}"),
            _ => format!("pr/{number}"),
        }
    }

    /// The page where the user makes a personal access token.
    pub fn token_page(&self) -> String {
        match self.service {
            Service::GitHub => format!("{}/settings/tokens", self.web),
            Service::GitLab => format!("{}/-/user_settings/personal_access_tokens", self.web),
            Service::Gitee => format!("{}/profile/personal_access_tokens", self.web),
        }
    }

    /// The project's page.
    pub fn project_page(&self, project: &str) -> String {
        format!("{}/{project}", self.web)
    }

    /// The page of `path` (with `/`) at `revision`.
    pub fn file_page(&self, project: &str, revision: &str, path: &str) -> String {
        let path = path.split('/').map(encode).collect::<Vec<_>>().join("/");
        let revision = encode(revision);
        match self.service {
            Service::GitLab => format!("{}/{project}/-/blob/{revision}/{path}", self.web),
            _ => format!("{}/{project}/blob/{revision}/{path}", self.web),
        }
    }

    /// The page that starts a pull request from `branch`.
    pub fn new_pull_page(&self, project: &str, branch: &str) -> String {
        match self.service {
            Service::GitHub => {
                format!("{}/{project}/compare/{}?expand=1", self.web, encode(branch))
            }
            Service::GitLab => format!(
                "{}/{project}/-/merge_requests/new?merge_request%5Bsource_branch%5D={}",
                self.web,
                encode(branch)
            ),
            Service::Gitee => format!("{}/{project}/pull/new", self.web),
        }
    }
}

/// A pull request as every service's is shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pull {
    pub number: u64,
    pub title: String,
    pub author: String,
    /// `open`, `closed` or `merged`.
    pub state: String,
    pub draft: bool,
    /// The branch it brings in, and the one it goes into.
    pub source: String,
    pub target: String,
    /// Its last commit, which builds are for.
    pub revision: String,
    pub url: String,
    pub created: String,
    pub updated: String,
    pub body: String,
}

/// A file a pull request changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileChange {
    pub path: String,
    /// The path before a rename.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous: Option<String>,
    /// `added`, `deleted`, `renamed` or `modified`.
    pub status: String,
    pub additions: u64,
    pub deletions: u64,
    /// What changed, as a unified diff's hunks, when the service gives it (not for binary
    /// files, nor for files too large for it to show).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patch: Option<String>,
}

/// A comment in a pull request's conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Comment {
    pub author: String,
    pub body: String,
    pub created: String,
}

pub(crate) fn text(value: &Value, path: &[&str]) -> String {
    let mut at = value;
    for key in path {
        at = &at[*key];
    }
    at.as_str().unwrap_or_default().to_string()
}

/// A count given as a number or, by Gitee, as a string.
pub(crate) fn count(value: &Value) -> u64 {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|s| s.trim().parse().ok()))
        .unwrap_or(0)
}

pub(crate) fn author(service: Service, value: &Value) -> String {
    match service {
        Service::GitLab => text(value, &["author", "username"]),
        _ => text(value, &["user", "login"]),
    }
}

/// One pull request from its service's JSON.
pub fn pull(service: Service, value: &Value) -> Pull {
    let gitlab = service == Service::GitLab;
    let raw = text(value, &["state"]);
    let merged = !value["merged_at"].is_null() && value.get("merged_at").is_some();
    let state = match raw.as_str() {
        "merged" => "merged",
        "opened" | "open" => "open",
        _ if merged => "merged",
        _ => "closed",
    };
    Pull {
        number: count(&value[if gitlab { "iid" } else { "number" }]),
        title: text(value, &["title"]),
        author: author(service, value),
        state: state.to_string(),
        draft: value["draft"].as_bool().unwrap_or(false)
            || value["work_in_progress"].as_bool().unwrap_or(false),
        source: if gitlab {
            text(value, &["source_branch"])
        } else {
            text(value, &["head", "ref"])
        },
        target: if gitlab {
            text(value, &["target_branch"])
        } else {
            text(value, &["base", "ref"])
        },
        revision: if gitlab {
            text(value, &["sha"])
        } else {
            text(value, &["head", "sha"])
        },
        url: text(value, &[if gitlab { "web_url" } else { "html_url" }]),
        created: text(value, &["created_at"]),
        updated: text(value, &["updated_at"]),
        body: text(value, &[if gitlab { "description" } else { "body" }]),
    }
}

/// The pull requests of a list answer.
pub fn pulls(service: Service, value: &Value) -> Vec<Pull> {
    value
        .as_array()
        .map(|items| items.iter().map(|item| pull(service, item)).collect())
        .unwrap_or_default()
}

/// The changed files of a files answer (GitLab's diffs are counted line by line).
pub fn files(service: Service, value: &Value) -> Vec<FileChange> {
    let items = value.as_array().map(Vec::as_slice).unwrap_or_default();
    items
        .iter()
        .map(|item| {
            if service == Service::GitLab {
                let status = if item["new_file"].as_bool() == Some(true) {
                    "added"
                } else if item["deleted_file"].as_bool() == Some(true) {
                    "deleted"
                } else if item["renamed_file"].as_bool() == Some(true) {
                    "renamed"
                } else {
                    "modified"
                };
                let diff = item["diff"].as_str().unwrap_or_default();
                let lines = || {
                    diff.lines()
                        .filter(|l| !l.starts_with("+++") && !l.starts_with("---"))
                };
                let path = text(item, &["new_path"]);
                let old = text(item, &["old_path"]);
                FileChange {
                    patch: (!diff.is_empty()).then(|| diff.to_string()),
                    previous: (status == "renamed" && old != path).then_some(old),
                    path,
                    status: status.to_string(),
                    additions: lines().filter(|l| l.starts_with('+')).count() as u64,
                    deletions: lines().filter(|l| l.starts_with('-')).count() as u64,
                }
            } else {
                let status = match text(item, &["status"]).as_str() {
                    "added" => "added",
                    "removed" | "deleted" => "deleted",
                    "renamed" => "renamed",
                    _ => "modified",
                };
                let previous = text(item, &["previous_filename"]);
                // Gitee writes the patch as an object holding the diff.
                let patch = item["patch"]
                    .as_str()
                    .or_else(|| item["patch"]["diff"].as_str())
                    .filter(|patch| !patch.is_empty())
                    .map(str::to_string);
                FileChange {
                    patch,
                    path: text(item, &["filename"]),
                    previous: (!previous.is_empty()).then_some(previous),
                    status: status.to_string(),
                    additions: count(&item["additions"]),
                    deletions: count(&item["deletions"]),
                }
            }
        })
        .collect()
}

/// A comment from its service's JSON.
pub fn comment(service: Service, item: &Value) -> Comment {
    Comment {
        author: author(service, item),
        body: text(item, &["body"]),
        created: text(item, &["created_at"]),
    }
}

/// The people's comments of a conversation answer (GitLab's own notes left out).
pub fn comments(service: Service, value: &Value) -> Vec<Comment> {
    let items = value.as_array().map(Vec::as_slice).unwrap_or_default();
    items
        .iter()
        .filter(|item| item["system"].as_bool() != Some(true))
        .map(|item| comment(service, item))
        .collect()
}

/// The user's name of a user answer.
pub fn login(service: Service, value: &Value) -> String {
    match service {
        Service::GitLab => text(value, &["username"]),
        _ => text(value, &["login"]),
    }
}

/// What a refusal of `host` means: `vcs-hosting.unauthorized` (401), `vcs-hosting.forbidden`
/// (403, often the limit for requests without a token), `vcs-hosting.not-found` (404), else
/// `vcs-hosting.failed`, each with the service's own message.
pub fn failure(host: &str, status: u16, body: &str) -> Error {
    let answer: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let message = ["message", "error_description", "error"]
        .iter()
        .find_map(|key| match &answer[*key] {
            Value::String(s) => Some(s.clone()),
            Value::Null => None,
            other => Some(other.to_string()),
        })
        .unwrap_or_default();
    // GitHub says only here what was wrong, such as that there is such a pull request already.
    let detail = answer["errors"]
        .as_array()
        .and_then(|errors| errors.iter().find_map(|error| error["message"].as_str()));
    let message = match detail {
        Some(detail) => format!("{message}: {detail}"),
        None => message,
    };
    let code = match status {
        401 => "vcs-hosting.unauthorized",
        403 | 429 => "vcs-hosting.forbidden",
        404 => "vcs-hosting.not-found",
        _ => "vcs-hosting.failed",
    };
    Error::new(code)
        .with("host", host)
        .with("status", status.to_string())
        .with("message", message)
}

#[cfg(test)]
#[path = "api_test.rs"]
mod tests;
