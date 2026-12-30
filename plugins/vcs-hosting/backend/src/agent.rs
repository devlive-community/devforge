//! The tools the plugin gives the IDE's agent (`aiTool`), as the user signed in: a pull request
//! opened from the branch checked out, and an answer written in the conversation of one.

use std::path::PathBuf;

use devforge_base::{Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::{self, NewPull};
use crate::git::Git;
use crate::{Host, Target, ask, hosted, parse, repositories_of, token_name};

#[derive(Debug, Deserialize)]
struct RunArgs {
    tool: String,
    input: Value,
    workspace: PathBuf,
}

#[derive(Debug, Deserialize)]
struct Input {
    title: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    base: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    repository: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Answer {
    number: u64,
    text: String,
    #[serde(default)]
    thread: Option<String>,
    #[serde(default)]
    repository: Option<String>,
    #[serde(default)]
    remote: Option<String>,
}

fn given(text: Option<String>) -> Option<String> {
    text.map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
}

/// The repository of `workspace` in the folder `named`, or its only one.
fn repository(workspace: &std::path::Path, named: Option<&str>) -> Result<PathBuf> {
    let known = repositories_of(workspace);
    let root = match (named, known.as_slice()) {
        (None, [only]) => Some(only.clone()),
        (None, _) => None,
        (Some(name), _) => {
            let folder: PathBuf = workspace.join(name.trim()).components().collect();
            known.into_iter().find(|root| *root == folder)
        }
    };
    root.ok_or_else(|| Error::new("vcs-hosting.which-repository"))
}

/// The hosted project of `target`, where the user has to be signed in.
fn signed_in(
    workspace: &std::path::Path,
    target: &Target,
    git: &Git,
    host: &dyn Host,
) -> Result<crate::Hosted> {
    let at = hosted(workspace, target, git, host)?;
    if host.secret(&token_name(&at.host)).ok().flatten().is_none() {
        return Err(Error::new("vcs-hosting.sign-in-needed").with("host", at.host.as_str()));
    }
    Ok(at)
}

fn answer(input: Answer, workspace: &std::path::Path, git: &Git, host: &dyn Host) -> Result<Value> {
    if input.text.trim().is_empty() {
        return Err(Error::new("vcs-hosting.comment-empty"));
    }
    let root = repository(workspace, input.repository.as_deref())?;
    let remote = match given(input.remote) {
        Some(remote) => remote,
        None => {
            // Where a fork's pull requests are, then the branch's own.
            let known = git.remotes(&root)?;
            let there = |name: &str| known.iter().any(|(known, _)| known == name);
            let own = git.branch(&root).and_then(|branch| {
                let key = format!("branch.{branch}.remote");
                git.run(&root, &["config", "--get", &key]).ok()
            });
            let own = given(own).filter(|name| there(name));
            let upstream = there("upstream").then(|| "upstream".to_string());
            upstream.or(own).unwrap_or_else(|| "origin".into())
        }
    };
    let at = signed_in(workspace, &Target { root, remote }, git, host)?;
    let (number, thread) = (input.number, given(input.thread));
    let call = match &thread {
        Some(thread) => at.api.reply(&at.project, number, thread, &input.text)?,
        None => at.api.comment(&at.project, number, &input.text),
    };
    ask(host, &at.host, call)?;
    let what = if thread.is_some() {
        "Answered the comment"
    } else {
        "Commented"
    };
    Ok(json!({ "text": format!("{what} on #{number}.") }))
}

/// The remote the branch checked out at `root` follows, and the branch's name there.
/// `vcs-hosting.not-pushed` (`branch`) when it follows none or has commits that one lacks.
fn pushed(git: &Git, root: &std::path::Path) -> Result<(String, String)> {
    let branch = git.branch(root).unwrap_or_default();
    let not_pushed = || Error::new("vcs-hosting.not-pushed").with("branch", branch.as_str());
    let config = |key: &str| {
        let name = format!("branch.{branch}.{key}");
        git.run(root, &["config", "--get", &name])
            .map_err(|_| not_pushed())
    };
    let (remote, merge) = (config("remote")?, config("merge")?);
    let left = git
        .run(root, &["rev-list", "--count", "@{upstream}..HEAD"])
        .map_err(|_| not_pushed())?;
    let name = merge.trim().strip_prefix("refs/heads/");
    match (left.trim(), name) {
        ("0", Some(name)) => Ok((remote.trim().to_string(), name.to_string())),
        _ => Err(not_pushed()),
    }
}

/// Runs the tool `args` names. Errors besides those of the window's calls:
/// `vcs-hosting.which-repository`, `vcs-hosting.not-pushed` (`branch`),
/// `vcs-hosting.sign-in-needed` (`host`), `vcs-hosting.same-branch` (`branch`).
pub fn run(args: Value, git: &Git, host: &dyn Host) -> Result<Value> {
    let RunArgs {
        tool,
        input,
        workspace,
    } = parse(args)?;
    match tool.as_str() {
        "create_pull_request" => create(parse(input)?, &workspace, git, host),
        "answer_pull_request" => answer(parse(input)?, &workspace, git, host),
        _ => Err(Error::new("plugin.extension.unsupported").with("tool", tool)),
    }
}

fn create(input: Input, workspace: &std::path::Path, git: &Git, host: &dyn Host) -> Result<Value> {
    let root = repository(workspace, input.repository.as_deref())?;
    let (remote, head) = pushed(git, &root)?;
    let at = signed_in(workspace, &Target { root, remote }, git, host)?;
    let base = match input.base.filter(|base| !base.trim().is_empty()) {
        Some(base) => base.trim().to_string(),
        None => {
            let about = ask(host, &at.host, at.api.about(&at.project))?;
            about["default_branch"]
                .as_str()
                .unwrap_or("main")
                .to_string()
        }
    };
    if base == head {
        return Err(Error::new("vcs-hosting.same-branch").with("branch", head));
    }
    let new = NewPull {
        title: input.title,
        body: input.body,
        head,
        base,
        draft: input.draft,
    };
    let answer = ask(host, &at.host, at.api.create_pull(&at.project, &new))?;
    let pull = api::pull(at.api.service, &answer);
    Ok(json!({
        "text": format!(
            "Opened #{} from {} into {}: {}",
            pull.number, new.head, new.base, pull.url
        )
    }))
}

#[cfg(test)]
#[path = "agent_test.rs"]
mod tests;
