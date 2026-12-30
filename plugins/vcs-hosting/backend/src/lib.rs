//! The VCS Hosting plugin's code: the pull requests (merge requests on GitLab) of the project's
//! repositories on GitHub, GitLab and Gitee, for its window (`ui/pulls/index.js`).
//!
//! A repository is hosted when one of its remotes is on github.com, gitee.com, gitlab.com or
//! the GitLab the setting `vcs-hosting.gitlabUrl` names (see [`remote`]). The services are
//! asked through the IDE's network (see [`api`]) with the user's token for the host, kept
//! among the plugin's secrets as `token:<host>`; without one, public projects are still read.
//!
//! The window calls (`pluginBackend/call`, with the window's project):
//!
//! - `repositories` → `{repositories: [{root, name, remote, service, host, project, branch,
//!   signedIn, tokenPage}], unhosted}`: each hosted remote of each repository, `origin` first;
//! - `publishable`, `owners` (`{host}`) and `publish` (`{root, host, name, ..}`): puts a folder
//!   that is on no service yet on one (see [`publish`]);
//! - `pulls` (`{root, remote, all, page?}`) → `{pulls: [..], more}`, open ones unless `all`;
//! - `pull` (`{root, remote, number, rows}`) → `{pull, files, comments, refs, abilities}`, files
//!   and comments null with `filesError` or `commentsError` (`{code, params}`) when the service
//!   refused them; with `rows`, each file has its changed lines as `rows` in place of `patch`;
//! - `review` (`{root, remote, number}`) → `{threads, opinions}`: the comments on lines and who
//!   approved, null with `threadsError` or `opinionsError`;
//! - `lineComment` (`{.., refs, place, body}`) → the thread it starts; `reply` (`{.., thread,
//!   body}`) → the comment added; `verdict` (`{.., verdict, head, body}`), `verdict` being
//!   `approve` or `requestChanges`; `merge` (`{.., method, head}`), `method` being `merge`,
//!   `squash` or `rebase`;
//! - `comment` (`{root, remote, number, body}`) → the comment added;
//! - `checkout` (`{root, remote, number}`) → `{branch}`: the pull request's commits as the
//!   branch `pr/<n>` (`mr/<n>` on GitLab);
//! - `checks` (`{root, remote, revision?}`) → `{checks: {<commit>: {state, builds}}}`: how the
//!   newest builds went, or all those of a commit; `buildLog` tells the files a line names as
//!   `places` (see [`places`]);
//! - `issues` (`{root, remote, all, mine}`) → `{issues: [..]}`, open ones unless `all`, those
//!   assigned to the user signed in with `mine`; `issue` (`{root, remote, number}`) → `{issue,
//!   comments, commentsError, started}`, `started` the branch made for it, or null;
//! - `issueComment` (`{root, remote, number, body}`) → the comment added;
//! - `startIssue` (`{root, remote, number, branch, latest}`) → `{branch, made}`: checks out a
//!   branch to work on it (see [`git::Git::start`]);
//! - `links` (`{root, remote, path?}`) → `{project, newIssue, file?, newPull?}`: pages to open;
//! - `signIn` (`{root, remote, token}`) → `{login}`: checks the token, then keeps it;
//!   `signOut` (`{root, remote}`) forgets it.

pub mod accounts;
pub mod agent;
pub mod api;
pub mod builds;
pub mod git;
pub mod issues;
pub mod places;
pub mod publish;
pub mod remote;
pub mod reviews;

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_process_sdk::roots::{Nested, project_roots};
use devforge_process_sdk::{Cx, Plugin, Reply, SendRequest, Sent, ServiceCall, UiCaller};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::{Api, Call, ITEMS_A_PAGE, PULLS_A_PAGE, State};
use crate::builds::Of;
use crate::git::Git;
use crate::places::Files;
use crate::remote::{address, service_of};
use crate::reviews::{Method, Place, Refs, Verdict};

/// The setting naming the address of a GitLab of the user's own.
pub const GITLAB_URL: &str = "vcs-hosting.gitlabUrl";
/// The settings naming the IDE's application with GitHub and GitLab, for device sign-ins.
pub const GITHUB_CLIENT_ID: &str = "vcs-hosting.githubClientId";
pub const GITLAB_CLIENT_ID: &str = "vcs-hosting.gitlabClientId";

/// The most bytes of an answer read.
pub(crate) const MAX_ANSWER: u64 = 16 << 20;
/// The most of a job's log to read; of a longer one, its end.
const MAX_LOG: u64 = 4 << 20;

/// What the plugin needs of the IDE.
pub trait Host {
    fn http(&self, request: &SendRequest) -> Result<Sent>;
    fn secret(&self, name: &str) -> Result<Option<String>>;
    fn set_secret(&self, name: &str, value: &str) -> Result<()>;
    fn delete_secret(&self, name: &str) -> Result<()>;
    /// The address of the user's own GitLab, if they gave one.
    fn gitlab(&self) -> Option<String>;
    /// The client id of the IDE's application with `service` the user set, if any.
    fn client_id(&self, service: crate::remote::Service) -> Option<String>;
}

struct HostOf<'a>(&'a Cx);

impl Host for HostOf<'_> {
    fn http(&self, request: &SendRequest) -> Result<Sent> {
        self.0.http(request)
    }

    fn secret(&self, name: &str) -> Result<Option<String>> {
        self.0.secret(name)
    }

    fn set_secret(&self, name: &str, value: &str) -> Result<()> {
        self.0.set_secret(name, value)
    }

    fn delete_secret(&self, name: &str) -> Result<()> {
        self.0.delete_secret(name)
    }

    fn gitlab(&self) -> Option<String> {
        text_setting(self.0, GITLAB_URL)
    }

    fn client_id(&self, service: crate::remote::Service) -> Option<String> {
        match service {
            crate::remote::Service::GitHub => text_setting(self.0, GITHUB_CLIENT_ID),
            crate::remote::Service::GitLab => text_setting(self.0, GITLAB_CLIENT_ID),
            crate::remote::Service::Gitee => None,
        }
    }
}

fn text_setting(cx: &Cx, key: &str) -> Option<String> {
    let value = cx.setting(key).ok().flatten()?;
    value
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// The secret holding the user's token for `host`.
pub(crate) fn token_name(host: &str) -> String {
    format!("token:{host}")
}

/// Whether `dir` is the top of a repository.
fn is_repository(dir: &Path) -> bool {
    dir.join(".git").exists()
}

/// The repositories of `project`: the one it is in, else those in the folders below it.
pub fn repositories_of(project: &Path) -> Vec<PathBuf> {
    let mut at = Some(project);
    while let Some(dir) = at {
        if is_repository(dir) {
            return vec![dir.to_path_buf()];
        }
        at = dir.parent();
    }
    project_roots(project, Nested::default(), is_repository)
}

fn parse<T: serde::de::DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|e| Error::new("plugin.ui-request.invalid").with("reason", e.to_string()))
}

/// The hosted remotes of `project`'s repositories.
pub fn repositories(project: &Path, git: &Git, host: &dyn Host) -> Value {
    let gitlab = host.gitlab();
    let mut found = Vec::new();
    let mut unhosted = 0;
    for root in repositories_of(project) {
        let remotes = git.remotes(&root).unwrap_or_default();
        let before = found.len();
        for (name, url) in remotes {
            let Some(at) = address(&url) else { continue };
            let Some(service) = service_of(&at.host, gitlab.as_deref()) else {
                continue;
            };
            let signed_in = matches!(host.secret(&token_name(&at.host)), Ok(Some(_)));
            let api = Api::new(service, &at.host, gitlab.as_deref(), None);
            found.push(json!({
                "root": root,
                "name": root.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                "remote": name,
                "service": service,
                "host": at.host,
                "project": at.path,
                "branch": git.branch(&root),
                "signedIn": signed_in,
                "tokenPage": api.token_page(),
            }));
        }
        if found.len() == before {
            unhosted += 1;
        }
    }
    json!({ "repositories": found, "unhosted": unhosted })
}

#[derive(Debug, Deserialize)]
struct Target {
    root: PathBuf,
    remote: String,
}

/// A hosted remote of one of the project's repositories, ready to ask.
struct Hosted {
    root: PathBuf,
    remote: String,
    host: String,
    project: String,
    api: Api,
}

fn hosted(project: &Path, target: &Target, git: &Git, host: &dyn Host) -> Result<Hosted> {
    let root = repositories_of(project)
        .into_iter()
        .find(|r| r == &target.root)
        .ok_or_else(|| {
            Error::new("vcs-hosting.repository-unknown")
                .with("root", target.root.display().to_string())
        })?;
    let url = git
        .remotes(&root)?
        .into_iter()
        .find(|(name, _)| name == &target.remote)
        .map(|(_, url)| url)
        .ok_or_else(|| {
            Error::new("vcs-hosting.remote-unknown").with("remote", target.remote.clone())
        })?;
    let gitlab = host.gitlab();
    let unhosted = || Error::new("vcs-hosting.not-hosted").with("url", url.clone());
    let at = address(&url).ok_or_else(unhosted)?;
    let service = service_of(&at.host, gitlab.as_deref()).ok_or_else(unhosted)?;
    let token = host.secret(&token_name(&at.host)).ok().flatten();
    Ok(Hosted {
        root,
        remote: target.remote.clone(),
        api: Api::new(service, &at.host, gitlab.as_deref(), token),
        host: at.host,
        project: at.path,
    })
}

/// The text of a job's log, from its end when it is longer than one answer; whether its
/// beginning is left out.
fn log_of(host: &dyn Host, at: &str, call: &Call) -> Result<(String, bool)> {
    let read = |headers: Vec<(String, String)>| {
        host.http(&SendRequest {
            method: call.method.to_string(),
            url: call.url.clone(),
            headers,
            max_bytes: Some(MAX_LOG),
            ..Default::default()
        })
    };
    let sent = read(call.headers.clone())?;
    if sent.status >= 400 {
        return Err(api::failure(at, sent.status, &sent.body));
    }
    let size = sent
        .headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .and_then(|(_, size)| size.parse::<u64>().ok());
    if let (true, Some(size)) = (sent.truncated, size) {
        let mut headers = call.headers.clone();
        let from = size.saturating_sub(MAX_LOG);
        headers.push(("Range".into(), format!("bytes={from}-")));
        let end = read(headers)?;
        // A server that knows no ranges answers from the beginning again.
        if end.status == 206 {
            return Ok((end.body, true));
        }
    }
    Ok((sent.body, false))
}

/// Sends `call` to `host`'s service; its answer as JSON, a refusal as its error.
fn ask(host: &dyn Host, at: &str, call: Call) -> Result<Value> {
    let sent = host.http(&SendRequest {
        method: call.method.to_string(),
        url: call.url,
        headers: call.headers,
        body: call.body,
        max_bytes: Some(MAX_ANSWER),
        ..Default::default()
    })?;
    if sent.status >= 400 {
        return Err(api::failure(at, sent.status, &sent.body));
    }
    // An approval or a merge may be answered with nothing.
    if sent.body.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&sent.body).map_err(|_| {
        Error::new("vcs-hosting.failed")
            .with("host", at)
            .with("status", sent.status.to_string())
            .with("message", "")
    })
}

/// The most pages of a conversation or of the files of a pull request that are read.
const MOST_PAGES: u32 = 10;

/// Sends `call` for each page of its list; the pages' items as one list.
fn ask_all(host: &dyn Host, at: &str, call: Call) -> Result<Value> {
    let mut found = Vec::new();
    for page in 1..=MOST_PAGES {
        let items = match ask(host, at, call.clone().page(page))? {
            Value::Array(items) => items,
            // Not a list: as it is.
            other if page == 1 => return Ok(other),
            _ => break,
        };
        let full = items.len() >= ITEMS_A_PAGE;
        found.extend(items);
        if !full {
            break;
        }
    }
    Ok(Value::Array(found))
}

/// Whether a list goes on after the page `answer`, which holds `size` items when full.
fn goes_on(answer: &Value, size: usize) -> bool {
    answer.as_array().is_some_and(|items| items.len() >= size)
}

fn first_page() -> u32 {
    1
}

#[derive(Debug, Deserialize)]
struct PullsArgs {
    #[serde(flatten)]
    target: Target,
    #[serde(default)]
    all: bool,
    #[serde(default = "first_page")]
    page: u32,
}

#[derive(Debug, Deserialize)]
struct BuildsArgs {
    #[serde(flatten)]
    target: Target,
    /// Whether to list only those of the branch checked out.
    #[serde(default)]
    current: bool,
}

#[derive(Debug, Deserialize)]
struct ChecksArgs {
    #[serde(flatten)]
    target: Target,
    /// The commit to tell about; the newest builds, whatever they are for, without one.
    revision: Option<String>,
}

#[derive(Debug, Deserialize)]
struct BuildArgs {
    #[serde(flatten)]
    target: Target,
    build: String,
}

#[derive(Debug, Deserialize)]
struct LogArgs {
    #[serde(flatten)]
    target: Target,
    job: String,
}

#[derive(Debug, Deserialize)]
struct PullArgs {
    #[serde(flatten)]
    target: Target,
    number: u64,
    #[serde(default)]
    body: String,
    #[serde(default)]
    rows: bool,
}

#[derive(Debug, Deserialize)]
struct LineArgs {
    #[serde(flatten)]
    target: Target,
    number: u64,
    refs: Refs,
    place: Place,
    body: String,
}

#[derive(Debug, Deserialize)]
struct ReplyArgs {
    #[serde(flatten)]
    target: Target,
    number: u64,
    thread: String,
    body: String,
}

#[derive(Debug, Deserialize)]
struct VerdictArgs {
    #[serde(flatten)]
    target: Target,
    number: u64,
    verdict: Verdict,
    head: String,
    #[serde(default)]
    body: String,
}

#[derive(Debug, Deserialize)]
struct MergeArgs {
    #[serde(flatten)]
    target: Target,
    number: u64,
    method: Method,
    head: String,
}

/// `error` for the window to word.
fn refusal(error: &Error) -> Value {
    json!({ "code": error.code(), "params": error.params() })
}

/// The changed files of `answer`, with their lines read when `rows`.
fn files_of(service: crate::remote::Service, answer: &Value, rows: bool) -> Value {
    let mut files = json!(api::files(service, answer));
    if let (true, Some(files)) = (rows, files.as_array_mut()) {
        for file in files.iter_mut().filter_map(Value::as_object_mut) {
            let patch = file.remove("patch");
            let patch = patch.as_ref().and_then(Value::as_str).unwrap_or_default();
            file.insert("rows".into(), json!(reviews::rows(patch)));
        }
    }
    files
}

#[derive(Debug, Deserialize)]
struct IssuesArgs {
    #[serde(flatten)]
    target: Target,
    #[serde(default = "first_page")]
    page: u32,
    #[serde(default)]
    all: bool,
    #[serde(default)]
    mine: bool,
}

#[derive(Debug, Deserialize)]
struct IssueArgs {
    #[serde(flatten)]
    target: Target,
    number: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    branch: String,
    #[serde(default)]
    latest: bool,
}

#[derive(Debug, Deserialize)]
struct LinksArgs {
    #[serde(flatten)]
    target: Target,
    #[serde(default)]
    path: Option<PathBuf>,
}

#[derive(Debug, Deserialize)]
struct HostArgs {
    host: String,
}

#[derive(Debug, Deserialize)]
struct SignInArgs {
    #[serde(flatten)]
    target: Target,
    token: String,
}

/// The name of the user signed in to `at`'s service.
fn login_at(host: &dyn Host, at: &Hosted) -> Result<String> {
    let known = accounts::accounts(host)
        .into_iter()
        .find(|account| account.host == at.host);
    match known {
        Some(account) => Ok(account.login),
        None => Ok(api::login(
            at.api.service,
            &ask(host, &at.host, at.api.user())?,
        )),
    }
}

/// Answers the window's call `method` for `project`.
pub fn handle(
    project: &Path,
    method: &str,
    params: Value,
    git: &Git,
    host: &dyn Host,
) -> Result<Value> {
    match method {
        "repositories" => Ok(repositories(project, git, host)),
        "publishable" => Ok(publish::publishable(project, git, host)),
        "owners" => {
            let args: HostArgs = parse(params)?;
            publish::owners_at(host, &args.host)
        }
        "publish" => publish::publish(project, parse(params)?, git, host),
        "pulls" => {
            let args: PullsArgs = parse(params)?;
            let at = hosted(project, &args.target, git, host)?;
            let state = if args.all { State::All } else { State::Open };
            let call = at.api.pulls(&at.project, state).page(args.page);
            let answer = ask(host, &at.host, call)?;
            Ok(json!({
                "pulls": api::pulls(at.api.service, &answer),
                "more": goes_on(&answer, PULLS_A_PAGE),
            }))
        }
        "pull" => {
            let args: PullArgs = parse(params)?;
            let at = hosted(project, &args.target, git, host)?;
            let service = at.api.service;
            let pull = ask(host, &at.host, at.api.pull(&at.project, args.number))?;
            // The files and the conversation are shown when the service gives them: GitLab
            // keeps its notes from users who have not signed in.
            let (files, files_error) =
                match ask_all(host, &at.host, at.api.files(&at.project, args.number)) {
                    // GitLab answers its diffs as a list; older ones only under `changes`.
                    Ok(files) if files.is_array() => {
                        (files_of(service, &files, args.rows), Value::Null)
                    }
                    Ok(files) => (files_of(service, &files["changes"], args.rows), Value::Null),
                    Err(error) => (Value::Null, refusal(&error)),
                };
            let (comments, comments_error) =
                match ask_all(host, &at.host, at.api.comments(&at.project, args.number)) {
                    Ok(comments) => (json!(api::comments(service, &comments)), Value::Null),
                    Err(error) => (Value::Null, refusal(&error)),
                };
            Ok(json!({
                "pull": api::pull(service, &pull),
                "refs": reviews::refs(service, &pull),
                "abilities": reviews::abilities(service),
                "files": files,
                "filesError": files_error,
                "comments": comments,
                "commentsError": comments_error,
            }))
        }
        "review" => {
            let args: PullArgs = parse(params)?;
            let at = hosted(project, &args.target, git, host)?;
            let service = at.api.service;
            let mut answer = json!({});
            match ask_all(host, &at.host, at.api.threads(&at.project, args.number)) {
                Ok(threads) => answer["threads"] = json!(reviews::threads(service, &threads)),
                Err(error) => answer["threadsError"] = refusal(&error),
            }
            match ask(host, &at.host, at.api.opinions(&at.project, args.number)) {
                Ok(said) => answer["opinions"] = json!(reviews::opinions(service, &said)),
                Err(error) => answer["opinionsError"] = refusal(&error),
            }
            Ok(answer)
        }
        "lineComment" => {
            let args: LineArgs = parse(params)?;
            if args.body.trim().is_empty() {
                return Err(Error::new("vcs-hosting.comment-empty"));
            }
            let at = hosted(project, &args.target, git, host)?;
            let call = at.api.line_comment(
                &at.project,
                args.number,
                &args.refs,
                &args.place,
                &args.body,
            );
            let answer = ask(host, &at.host, call)?;
            let threads = reviews::threads(at.api.service, &json!([answer]));
            Ok(json!(threads.first()))
        }
        "reply" => {
            let args: ReplyArgs = parse(params)?;
            if args.body.trim().is_empty() {
                return Err(Error::new("vcs-hosting.comment-empty"));
            }
            let at = hosted(project, &args.target, git, host)?;
            let call = at
                .api
                .reply(&at.project, args.number, &args.thread, &args.body)?;
            let answer = ask(host, &at.host, call)?;
            Ok(json!(api::comment(at.api.service, &answer)))
        }
        "verdict" => {
            let args: VerdictArgs = parse(params)?;
            let at = hosted(project, &args.target, git, host)?;
            let calls = at.api.verdict(
                &at.project,
                args.number,
                args.verdict,
                &args.head,
                &args.body,
            )?;
            for call in calls {
                ask(host, &at.host, call)?;
            }
            Ok(Value::Null)
        }
        "merge" => {
            let args: MergeArgs = parse(params)?;
            let at = hosted(project, &args.target, git, host)?;
            let call = at
                .api
                .merge(&at.project, args.number, args.method, &args.head);
            ask(host, &at.host, call).map_err(reviews::merge_refusal)?;
            Ok(Value::Null)
        }
        "comment" => {
            let args: PullArgs = parse(params)?;
            if args.body.trim().is_empty() {
                return Err(Error::new("vcs-hosting.comment-empty"));
            }
            let at = hosted(project, &args.target, git, host)?;
            let answer = ask(
                host,
                &at.host,
                at.api.comment(&at.project, args.number, &args.body),
            )?;
            Ok(json!(api::comment(at.api.service, &answer)))
        }
        "checkout" => {
            let args: PullArgs = parse(params)?;
            let at = hosted(project, &args.target, git, host)?;
            let branch = at.api.branch(args.number);
            let credential = accounts::credential(host, at.api.service, &at.host);
            git.checkout(
                &at.root,
                &at.remote,
                &at.api.head_ref(args.number),
                &branch,
                credential.as_ref(),
            )?;
            Ok(json!({ "branch": branch }))
        }
        "issues" => {
            let args: IssuesArgs = parse(params)?;
            let at = hosted(project, &args.target, git, host)?;
            let state = if args.all { State::All } else { State::Open };
            let of = args.mine.then(|| login_at(host, &at)).transpose()?;
            let mut found = Vec::new();
            let mut more = false;
            for call in at.api.issues(&at.project, state, of.as_deref()) {
                let answer = ask(host, &at.host, call.page(args.page))?;
                more |= goes_on(&answer, ITEMS_A_PAGE);
                found.extend(issues::issues(at.api.service, &answer));
            }
            found.sort_by(|a, b| b.updated.cmp(&a.updated));
            Ok(json!({ "issues": found, "more": more }))
        }
        "issue" => {
            let args: IssueArgs = parse(params)?;
            let number = issues::checked(&args.number)?;
            let at = hosted(project, &args.target, git, host)?;
            let service = at.api.service;
            let issue = ask(host, &at.host, at.api.issue(&at.project, number))?;
            let talk = ask_all(host, &at.host, at.api.issue_comments(&at.project, number));
            let (comments, comments_error) = match talk {
                Ok(comments) => (json!(api::comments(service, &comments)), Value::Null),
                Err(error) => (
                    Value::Null,
                    json!({ "code": error.code(), "params": error.params() }),
                ),
            };
            Ok(json!({
                "issue": issues::issue(service, &issue),
                "comments": comments,
                "commentsError": comments_error,
                "started": git.branch_for(&at.root, &format!("#{number}")),
            }))
        }
        "issueComment" => {
            let args: IssueArgs = parse(params)?;
            let number = issues::checked(&args.number)?;
            if args.body.trim().is_empty() {
                return Err(Error::new("vcs-hosting.comment-empty"));
            }
            let at = hosted(project, &args.target, git, host)?;
            let call = at.api.issue_comment(&at.project, number, &args.body);
            let answer = ask(host, &at.host, call)?;
            Ok(json!(api::comment(at.api.service, &answer)))
        }
        "startIssue" => {
            let args: IssueArgs = parse(params)?;
            let number = issues::checked(&args.number)?;
            let at = hosted(project, &args.target, git, host)?;
            let credential = accounts::credential(host, at.api.service, &at.host);
            let branch = args.branch.trim();
            let issue = format!("#{number}");
            let made = git.start(
                &at.root,
                &at.remote,
                branch,
                &issue,
                args.latest,
                credential.as_ref(),
            )?;
            Ok(json!({ "branch": branch, "made": made }))
        }
        "builds" => {
            let args: BuildsArgs = parse(params)?;
            let at = hosted(project, &args.target, git, host)?;
            let branch = git.branch(&at.root);
            let of = branch.as_deref().filter(|_| args.current).map(Of::Branch);
            let answer = ask(host, &at.host, at.api.builds(&at.project, of)?)?;
            Ok(json!({
                "builds": builds::builds(at.api.service, &answer),
                "branch": branch,
            }))
        }
        "checks" => {
            let args: ChecksArgs = parse(params)?;
            let at = hosted(project, &args.target, git, host)?;
            if at.api.service == crate::remote::Service::Gitee {
                return Ok(json!({ "checks": {} }));
            }
            let of = args.revision.as_deref().map(Of::Revision);
            let answer = ask(host, &at.host, at.api.builds(&at.project, of)?)?;
            let found = builds::builds(at.api.service, &answer);
            Ok(json!({ "checks": builds::checks(found) }))
        }
        "build" => {
            let args: BuildArgs = parse(params)?;
            let at = hosted(project, &args.target, git, host)?;
            let build = ask(host, &at.host, at.api.build(&at.project, &args.build)?)?;
            let jobs = ask(host, &at.host, at.api.jobs(&at.project, &args.build)?)?;
            Ok(json!({
                "build": builds::build(at.api.service, &build),
                "jobs": builds::jobs(at.api.service, &jobs),
            }))
        }
        "buildLog" => {
            let args: LogArgs = parse(params)?;
            let at = hosted(project, &args.target, git, host)?;
            let call = at.api.log(&at.project, &args.job)?;
            if at.api.service == crate::remote::Service::GitHub && !at.api.signed_in() {
                return Err(Error::new("vcs-hosting.log-sign-in").with("host", at.host.clone()));
            }
            let (log, end) = log_of(host, &at.host, &call)?;
            let (mut lines, cut) = builds::lines(at.api.service, &log);
            // Without the list of files the log is shown as well, only nothing leads anywhere.
            let kept = git.run(&at.root, &["ls-files", "-z"]).unwrap_or_default();
            let files = Files::new(&at.project, kept.split('\0'));
            for line in &mut lines {
                line.places = files.places(&line.text);
            }
            Ok(json!({ "root": at.root, "lines": lines, "cut": cut || end }))
        }
        "buildAgain" | "buildStop" => {
            let args: BuildArgs = parse(params)?;
            let at = hosted(project, &args.target, git, host)?;
            let call = match method {
                "buildAgain" => at.api.run_again(&at.project, &args.build)?,
                _ => at.api.stop_build(&at.project, &args.build)?,
            };
            ask(host, &at.host, call)?;
            Ok(Value::Null)
        }
        "links" => {
            let args: LinksArgs = parse(params)?;
            let at = hosted(project, &args.target, git, host)?;
            let mut links = json!({
                "project": at.api.project_page(&at.project),
                "newIssue": at.api.new_issue_page(&at.project),
            });
            if let Some(path) = args.path
                && let Ok(inside) = path.strip_prefix(&at.root)
                && !inside.as_os_str().is_empty()
            {
                let relative: Vec<String> = inside
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().to_string())
                    .collect();
                let revision = git.revision(&at.root)?;
                links["file"] = json!(at.api.file_page(
                    &at.project,
                    &revision,
                    &relative.join("/")
                ));
            }
            if let Some(branch) = git.branch(&at.root) {
                links["newPull"] = json!(at.api.new_pull_page(&at.project, &branch));
            }
            Ok(links)
        }
        "signIn" => {
            let args: SignInArgs = parse(params)?;
            let token = args.token.trim();
            if token.is_empty() {
                return Err(Error::new("vcs-hosting.token-empty"));
            }
            let at = hosted(project, &args.target, git, host)?;
            let api = Api::new(
                at.api.service,
                &at.host,
                host.gitlab().as_deref(),
                Some(token.to_string()),
            );
            let user = ask(host, &at.host, api.user())?;
            let login = api::login(at.api.service, &user);
            accounts::remember(host, at.api.service, &at.host, &login, token)?;
            Ok(json!({ "login": login }))
        }
        "signOut" => {
            let target: Target = parse(params)?;
            let at = hosted(project, &target, git, host)?;
            accounts::forget(host, &at.host)?;
            Ok(Value::Null)
        }
        _ => Err(Error::new("plugin.ui-request.unsupported").with("method", method)),
    }
}

/// The plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct HostingPlugin {
    sessions: accounts::Sessions,
}

/// The service other plugins call (`devforge:vcs-hosting/pulls@1.0.0`): a project's hosted
/// repositories, their pull requests, one with its files (and their patches) and
/// conversation, a comment added to it, the comments on its lines (`review`), and what was
/// built for a commit (`checks`, `build`, `buildLog`), as the user signed in. Each call names
/// the project (`project`, absolute) besides what the window's call takes. A caller has to
/// expect `plugin.service.unsupported` of an older version that lacks a method.
pub const PULLS_SERVICE: &str = "pulls";
const SERVICE_METHODS: &[&str] = &[
    "repositories",
    "pulls",
    "pull",
    "comment",
    "review",
    "checks",
    "build",
    "buildLog",
];

/// Answers a call `method` of the pulls service. Errors: `plugin.service.unsupported`
/// (`method`), `vcs-hosting.no-project`, and those of the window's calls.
pub fn serve_pulls(method: &str, args: Value, git: &Git, host: &dyn Host) -> Result<Value> {
    if !SERVICE_METHODS.contains(&method) {
        return Err(Error::new("plugin.service.unsupported").with("method", method));
    }
    let project = args["project"].as_str().map(PathBuf::from);
    match project {
        Some(project) if project.is_absolute() => handle(&project, method, args, git, host),
        _ => Err(Error::new("vcs-hosting.no-project")),
    }
}

impl Plugin for HostingPlugin {
    fn call_service(&self, cx: &Cx, call: ServiceCall, reply: Reply) {
        if call.implementation != PULLS_SERVICE {
            reply.send(Err(Error::new("plugin.service.unsupported")
                .with("implementation", call.implementation)
                .with("method", call.method)));
            return;
        }
        let answer = Git::located()
            .and_then(|git| serve_pulls(&call.method, call.args.clone(), &git, &HostOf(cx)));
        reply.send(answer);
    }

    fn ui_request(&self, cx: &Cx, caller: &UiCaller, method: &str, params: Value) -> Result<Value> {
        let project = caller
            .project
            .as_deref()
            .ok_or_else(|| Error::new("vcs-hosting.no-project"))?;
        handle(project, method, params, &Git::located()?, &HostOf(cx))
    }

    fn call_extension(
        &self,
        cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        if (implementation, method) == ("agent", "run") {
            return agent::run(args, &Git::located()?, &HostOf(cx));
        }
        if implementation != "accounts" {
            return Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method));
        }
        accounts::call(&HostOf(cx), &self.sessions, method, args)
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
