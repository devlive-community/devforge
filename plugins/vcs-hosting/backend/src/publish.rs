//! Putting a project of this computer on a hosting service: a project is made there for the
//! user or one of their organizations, becomes a remote of the repository, and gets the branch
//! checked out. A folder without a repository gets one first; its files are left to the user
//! to commit, since not every one may be meant for others.

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::accounts;
use crate::api::{Api, Call, count, text};
use crate::git::Git;
use crate::remote::{Service, address, encode, service_of};
use crate::{Host, ask, refusal, repositories_of, token_name};

/// The longest name of a project.
const LONGEST_NAME: usize = 100;

/// A project to make.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewProject {
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Whether only those it is shared with see it.
    pub private: bool,
    /// The organization it is made for (a group's number on GitLab); the user's own without.
    #[serde(default)]
    pub owner: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct PublishArgs {
    root: PathBuf,
    host: String,
    #[serde(flatten)]
    new: NewProject,
}

/// `name` when a project can have it on every service.
fn checked(name: &str) -> Result<&str> {
    let name = name.trim();
    let right = (1..=LONGEST_NAME).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && !name.ends_with('.')
        && !name.ends_with(".git");
    right
        .then_some(name)
        .ok_or_else(|| Error::new("vcs-hosting.name-invalid").with("name", name))
}

/// A name for the project in the folder `name`.
fn proposed(name: &str) -> String {
    let words: Vec<&str> = name
        .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
        .filter(|word| !word.is_empty())
        .collect();
    let name = words.join("-");
    let name = name.trim_matches(['-', '_', '.']);
    checked(name).unwrap_or_default().to_string()
}

impl Api {
    /// The organizations the user may make projects for.
    pub fn owners(&self) -> Call {
        let list = match self.service {
            Service::GitLab => "groups?min_access_level=30&per_page=100",
            _ => "user/orgs?per_page=100",
        };
        self.call("GET", format!("{}/{list}", self.base()), None)
    }

    /// Makes a project.
    pub fn create_project(&self, new: &NewProject) -> Call {
        let base = self.base();
        let owner = new.owner.as_deref().filter(|owner| !owner.is_empty());
        if self.service == Service::GitLab {
            let mut body = json!({
                "name": new.name, "path": new.name, "description": new.description,
                "visibility": if new.private { "private" } else { "public" },
            });
            if let Some(id) = owner.and_then(|owner| owner.parse::<u64>().ok()) {
                body["namespace_id"] = json!(id);
            }
            return self.call("POST", format!("{base}/projects"), Some(body));
        }
        let url = match owner {
            Some(owner) => format!("{base}/orgs/{}/repos", encode(owner)),
            None => format!("{base}/user/repos"),
        };
        let body = json!({
            "name": new.name, "description": new.description, "private": new.private,
        });
        self.call("POST", url, Some(body))
    }
}

/// The organizations of an answer to [`Api::owners`]: `{id, name}`.
fn owners(service: Service, answer: &Value) -> Vec<Value> {
    let items = answer.as_array().map(Vec::as_slice).unwrap_or_default();
    items
        .iter()
        .map(|item| match service {
            Service::GitLab => json!({
                "id": count(&item["id"]).to_string(),
                "name": text(item, &["full_path"]),
            }),
            _ => json!({ "id": text(item, &["login"]), "name": text(item, &["login"]) }),
        })
        .collect()
}

/// The folders of `project` that are on no service yet: its repositories without a remote
/// there, or the project itself when it has no repository.
fn unpublished(project: &Path, git: &Git, host: &dyn Host) -> Vec<(PathBuf, bool)> {
    let roots = repositories_of(project);
    if roots.is_empty() {
        return vec![(project.to_path_buf(), false)];
    }
    let gitlab = host.gitlab();
    let hosted = |url: &str| {
        address(url).is_some_and(|at| service_of(&at.host, gitlab.as_deref()).is_some())
    };
    roots
        .into_iter()
        .filter(|root| {
            let remotes = git.remotes(root).unwrap_or_default();
            !remotes.iter().any(|(_, url)| hosted(url))
        })
        .map(|root| (root, true))
        .collect()
}

/// Whether a commit is checked out at `root`.
fn has_commits(git: &Git, root: &Path) -> bool {
    git.run(root, &["rev-parse", "--verify", "--quiet", "HEAD"])
        .is_ok()
}

/// What can be published, and as whom: `{folders: [{root, name, proposed, repository, commits,
/// branch}], accounts: [{service, host, login}]}`.
pub(crate) fn publishable(project: &Path, git: &Git, host: &dyn Host) -> Value {
    let folders: Vec<Value> = unpublished(project, git, host)
        .into_iter()
        .map(|(root, repository)| {
            let name = root
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default();
            json!({
                "root": root,
                "proposed": proposed(&name),
                "name": name,
                "repository": repository,
                "commits": repository && has_commits(git, &root),
                "branch": repository.then(|| git.branch(&root)).flatten(),
            })
        })
        .collect();
    json!({ "folders": folders, "accounts": accounts::accounts(host) })
}

/// The API at `at` as the user signed in there; `vcs-hosting.sign-in-needed` (`host`) else.
fn signed_in(host: &dyn Host, at: &str) -> Result<Api> {
    let needed = || Error::new("vcs-hosting.sign-in-needed").with("host", at);
    let account = accounts::accounts(host)
        .into_iter()
        .find(|account| account.host == at)
        .ok_or_else(needed)?;
    let token = host.secret(&token_name(at))?.ok_or_else(needed)?;
    let gitlab = host.gitlab();
    Ok(Api::new(
        account.service,
        at,
        gitlab.as_deref(),
        Some(token),
    ))
}

/// The organizations at `at` the user may publish for: `{owners: [{id, name}]}`.
pub(crate) fn owners_at(host: &dyn Host, at: &str) -> Result<Value> {
    let api = signed_in(host, at)?;
    let answer = ask(host, at, api.owners())?;
    Ok(json!({ "owners": owners(api.service, &answer) }))
}

/// Publishes a folder of `project`: `{url, remote, branch, pushed, problem}`. The project is
/// there even when its commits could not be sent: `problem` then says why. Errors:
/// `vcs-hosting.name-invalid` (`name`), `vcs-hosting.published` (`root`),
/// `vcs-hosting.sign-in-needed` (`host`) and what the service refuses.
pub(crate) fn publish(
    project: &Path,
    args: PublishArgs,
    git: &Git,
    host: &dyn Host,
) -> Result<Value> {
    let mut new = args.new;
    new.name = checked(&new.name)?.to_string();
    new.description = new.description.trim().to_string();
    let (root, repository) = unpublished(project, git, host)
        .into_iter()
        .find(|(root, _)| *root == args.root)
        .ok_or_else(|| {
            Error::new("vcs-hosting.published").with("root", args.root.display().to_string())
        })?;
    let api = signed_in(host, &args.host)?;
    let answer = ask(host, &args.host, api.create_project(&new))?;
    let page = text(&answer, &["web_url"]);
    let page = if page.is_empty() {
        text(&answer, &["html_url"])
    } else {
        page
    };
    let page = page.trim_end_matches(".git").to_string();
    let url = ["http_url_to_repo", "clone_url"]
        .iter()
        .map(|key| text(&answer, &[key]))
        .find(|url| !url.is_empty())
        .unwrap_or_else(|| format!("{page}.git"));

    if !repository {
        git.run(&root, &["init", "-q", "-b", "main"])?;
    }
    let taken = git.remotes(&root)?;
    let free = |name: &&str| !taken.iter().any(|(known, _)| known == name);
    let named = json!(api.service);
    let remote = ["origin", named.as_str().unwrap_or("hosted"), "published"]
        .into_iter()
        .find(free)
        .unwrap_or("devforge");
    git.run(&root, &["remote", "add", remote, &url])?;

    let branch = git.branch(&root);
    let mut problem = Value::Null;
    let mut pushed = false;
    if let Some(branch) = branch.as_deref().filter(|_| has_commits(git, &root)) {
        let credential = accounts::credential(host, api.service, &args.host);
        let sent = git.run_as(
            &root,
            &["push", "-q", "-u", remote, branch],
            credential.as_ref(),
        );
        match sent {
            Ok(_) => pushed = true,
            Err(error) => problem = refusal(&error),
        }
    }
    Ok(json!({
        "url": page,
        "remote": remote,
        "branch": branch,
        "pushed": pushed,
        "problem": problem,
    }))
}

#[cfg(test)]
#[path = "publish_test.rs"]
mod tests;
