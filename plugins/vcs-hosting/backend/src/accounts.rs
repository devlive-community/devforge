//! The user's accounts on GitHub, GitLab (gitlab.com or their own) and Gitee, for the
//! platform's `account` extension point: listed and signed out from the Accounts settings page,
//! signed in there with a code approved in the browser (the services' device sign-in, where the
//! IDE has an application registered with the service) or with a token, and lent to git for
//! fetching and pushing over https.
//!
//! An account is the token for a host, kept among the plugin's secrets as `token:<host>` (the
//! same the Pull Requests window uses), and its entry in the list kept as the secret
//! `accounts`.

use std::collections::HashMap;
use std::sync::Mutex;

use devforge_base::{Error, Result};
use devforge_process_sdk::SendRequest;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::api::{self, Api};
use crate::remote::{Service, encode, host_of};
use crate::{Host, MAX_ANSWER, token_name};

/// The secret listing the accounts.
const LIST: &str = "accounts";
/// What device sign-ins ask to do: read and write repositories and their pull requests.
const GITHUB_SCOPES: &str = "repo read:user";
const GITLAB_SCOPES: &str = "api read_user write_repository";
/// The device sign-in's grant.
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// The IDE's applications registered with the services, as the build names them; the settings
/// `vcs-hosting.githubClientId` and `vcs-hosting.gitlabClientId` take their place when set.
pub fn built_client_id(service: Service) -> Option<&'static str> {
    match service {
        Service::GitHub => option_env!("DEVFORGE_GITHUB_CLIENT_ID"),
        Service::GitLab => option_env!("DEVFORGE_GITLAB_CLIENT_ID"),
        Service::Gitee => None,
    }
    .filter(|id| !id.is_empty())
}

/// An account as the list keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub service: Service,
    pub host: String,
    pub login: String,
}

/// The service a provider of the manifest stands for.
fn service_named(name: &str) -> Result<Service> {
    match name {
        "github" => Ok(Service::GitHub),
        "gitlab" => Ok(Service::GitLab),
        "gitee" => Ok(Service::Gitee),
        _ => Err(Error::new("vcs-hosting.service-unknown").with("service", name)),
    }
}

/// The host signed in to: the service's own, or the one given for a GitLab.
fn host_for(service: Service, given: Option<&str>) -> Result<String> {
    let given = given.map(str::trim).filter(|h| !h.is_empty());
    match (service, given) {
        (Service::GitHub, _) => Ok("github.com".into()),
        (Service::Gitee, _) => Ok("gitee.com".into()),
        (Service::GitLab, None) => Ok("gitlab.com".into()),
        (Service::GitLab, Some(host)) => {
            let url = if host.contains("://") {
                host.to_string()
            } else {
                format!("https://{host}")
            };
            host_of(&url).ok_or_else(|| Error::new("vcs-hosting.host-invalid").with("host", host))
        }
    }
}

/// The service's web address at `at`: the user's own GitLab's as they gave it.
fn web(host: &dyn Host, service: Service, at: &str) -> String {
    Api::new(service, at, host.gitlab().as_deref(), None).web
}

/// The accounts kept.
pub fn accounts(host: &dyn Host) -> Vec<Account> {
    host.secret(LIST)
        .ok()
        .flatten()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn keep_list(host: &dyn Host, list: &[Account]) -> Result<()> {
    host.set_secret(LIST, &json!(list).to_string())
}

/// Keeps `token` as the account `login` of `service` at `at`, in place of one there before.
pub fn remember(
    host: &dyn Host,
    service: Service,
    at: &str,
    login: &str,
    token: &str,
) -> Result<()> {
    host.set_secret(&token_name(at), token)?;
    let mut list = accounts(host);
    list.retain(|account| account.host != at);
    list.push(Account {
        service,
        host: at.to_string(),
        login: login.to_string(),
    });
    keep_list(host, &list)
}

/// Forgets the account at `at`.
pub fn forget(host: &dyn Host, at: &str) -> Result<()> {
    host.delete_secret(&token_name(at))?;
    let mut list = accounts(host);
    list.retain(|account| account.host != at);
    keep_list(host, &list)
}

/// Sends `request`, reading the answer as JSON whatever its status.
fn send(host: &dyn Host, request: SendRequest) -> Result<(u16, Value)> {
    let sent = host.http(&request)?;
    let value = serde_json::from_str(&sent.body).unwrap_or(Value::Null);
    Ok((sent.status, value))
}

fn form(url: String, fields: &[(&str, &str)]) -> SendRequest {
    let body = fields
        .iter()
        .map(|(key, value)| format!("{key}={}", encode(value)))
        .collect::<Vec<_>>()
        .join("&");
    SendRequest {
        method: "POST".into(),
        url,
        headers: vec![
            ("Accept".into(), "application/json".into()),
            (
                "Content-Type".into(),
                "application/x-www-form-urlencoded".into(),
            ),
        ],
        body: Some(body),
        max_bytes: Some(MAX_ANSWER),
        ..Default::default()
    }
}

/// Checks `token` with the service and names its user.
fn login_of(host: &dyn Host, service: Service, at: &str, token: &str) -> Result<String> {
    let api = Api::new(
        service,
        at,
        host.gitlab().as_deref(),
        Some(token.to_string()),
    );
    let call = api.user();
    let sent = host.http(&SendRequest {
        method: call.method.into(),
        url: call.url,
        headers: call.headers,
        body: call.body,
        max_bytes: Some(MAX_ANSWER),
        ..Default::default()
    })?;
    if sent.status >= 400 {
        return Err(api::failure(at, sent.status, &sent.body));
    }
    let user: Value = serde_json::from_str(&sent.body).unwrap_or(Value::Null);
    let login = api::login(service, &user);
    if login.is_empty() {
        return Err(Error::new("vcs-hosting.unauthorized").with("host", at));
    }
    Ok(login)
}

/// What reaches git over https at `at` with the account of `service` there: the user name the
/// service wants with a token, and the token.
pub fn credential(host: &dyn Host, service: Service, at: &str) -> Option<(String, String)> {
    let account = accounts(host)
        .into_iter()
        .find(|account| account.host == at && account.service == service)?;
    let token = host.secret(&token_name(at)).ok().flatten()?;
    let username = match service {
        Service::GitHub => "x-access-token".to_string(),
        Service::GitLab => "oauth2".to_string(),
        Service::Gitee => account.login,
    };
    Some((username, token))
}

/// A device sign-in under way.
#[derive(Debug, Clone)]
struct Pending {
    service: Service,
    host: String,
    client_id: String,
    device_code: String,
}

/// The device sign-ins under way, by the session the page holds.
#[derive(Debug, Default)]
pub struct Sessions {
    pending: Mutex<HashMap<String, Pending>>,
    next: Mutex<u64>,
}

impl Sessions {
    fn add(&self, pending: Pending) -> String {
        let mut next = self.next.lock().unwrap_or_else(|p| p.into_inner());
        *next += 1;
        let session = format!("s{}", *next);
        self.pending
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(session.clone(), pending);
        session
    }

    fn get(&self, session: &str) -> Option<Pending> {
        self.pending
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(session)
            .cloned()
    }

    fn end(&self, session: &str) {
        self.pending
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(session);
    }
}

#[derive(Debug, Deserialize)]
struct Args {
    service: String,
    #[serde(default)]
    host: Option<String>,
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    session: Option<String>,
    #[serde(default)]
    id: Option<String>,
}

/// The client id of the IDE's application with `service` at `at`, if it has one there: the
/// build's serves only github.com and gitlab.com, the setting's any host.
fn client_id(host: &dyn Host, service: Service, at: &str) -> Option<String> {
    let built = || {
        matches!(at, "github.com" | "gitlab.com")
            .then(|| built_client_id(service).map(str::to_string))
            .flatten()
    };
    match service {
        Service::Gitee => None,
        _ => host.client_id(service).or_else(built),
    }
}

/// Answers the platform's call of `method` (see the module's documentation).
pub fn call(host: &dyn Host, sessions: &Sessions, method: &str, args: Value) -> Result<Value> {
    let args: Args = serde_json::from_value(args)
        .map_err(|e| Error::new("plugin.extension.invalid").with("reason", e.to_string()))?;
    let service = service_named(&args.service)?;
    match method {
        "accounts" => Ok(json!(
            accounts(host)
                .into_iter()
                .filter(|account| account.service == service)
                .map(|account| json!({
                    "id": account.host,
                    "host": account.host,
                    "login": account.login,
                }))
                .collect::<Vec<_>>()
        )),
        "signInMethods" => {
            let at = host_for(service, args.host.as_deref())?;
            let api = Api::new(service, &at, host.gitlab().as_deref(), None);
            let device = client_id(host, service, &at).is_some();
            Ok(json!({ "device": device, "tokenPage": api.token_page() }))
        }
        "deviceStart" => {
            let at = host_for(service, args.host.as_deref())?;
            let client = client_id(host, service, &at)
                .ok_or_else(|| Error::new("vcs-hosting.device-unavailable"))?;
            let url = match service {
                Service::GitHub => "https://github.com/login/device/code".to_string(),
                _ => format!("{}/oauth/authorize_device", web(host, service, &at)),
            };
            let scopes = if service == Service::GitHub {
                GITHUB_SCOPES
            } else {
                GITLAB_SCOPES
            };
            let (status, answer) = send(
                host,
                form(url, &[("client_id", &client), ("scope", scopes)]),
            )?;
            let text = |key: &str| answer[key].as_str().unwrap_or_default().to_string();
            if status >= 400 || text("device_code").is_empty() {
                return Err(api::failure(&at, status.max(400), &answer.to_string()));
            }
            let verification = answer["verification_uri"]
                .as_str()
                .unwrap_or_default()
                .to_string();
            let session = sessions.add(Pending {
                service,
                host: at,
                client_id: client,
                device_code: text("device_code"),
            });
            Ok(json!({
                "session": session,
                "userCode": text("user_code"),
                "verificationUri": verification,
                "interval": answer["interval"].as_u64().unwrap_or(5),
                "expiresIn": answer["expires_in"].as_u64().unwrap_or(900),
            }))
        }
        "devicePoll" => {
            let session = args.session.unwrap_or_default();
            let pending = sessions
                .get(&session)
                .ok_or_else(|| Error::new("vcs-hosting.session-unknown"))?;
            let url = match pending.service {
                Service::GitHub => "https://github.com/login/oauth/access_token".to_string(),
                _ => format!("{}/oauth/token", web(host, pending.service, &pending.host)),
            };
            let (_, answer) = send(
                host,
                form(
                    url,
                    &[
                        ("client_id", &pending.client_id),
                        ("device_code", &pending.device_code),
                        ("grant_type", DEVICE_GRANT),
                    ],
                ),
            )?;
            if let Some(token) = answer["access_token"].as_str().filter(|t| !t.is_empty()) {
                sessions.end(&session);
                let login = login_of(host, pending.service, &pending.host, token)?;
                remember(host, pending.service, &pending.host, &login, token)?;
                return Ok(json!({
                    "status": "done",
                    "account": {"id": pending.host, "host": pending.host, "login": login},
                }));
            }
            let status = match answer["error"].as_str().unwrap_or_default() {
                "authorization_pending" => "pending",
                "slow_down" => "slowDown",
                "access_denied" => "denied",
                _ => "expired",
            };
            if matches!(status, "denied" | "expired") {
                sessions.end(&session);
            }
            Ok(json!({ "status": status }))
        }
        "tokenSignIn" => {
            let at = host_for(service, args.host.as_deref())?;
            let token = args.token.unwrap_or_default();
            let token = token.trim();
            if token.is_empty() {
                return Err(Error::new("vcs-hosting.token-empty"));
            }
            let login = login_of(host, service, &at, token)?;
            remember(host, service, &at, &login, token)?;
            Ok(json!({ "id": at, "host": at, "login": login }))
        }
        "signOut" => {
            let id = args.id.unwrap_or_default();
            if accounts(host)
                .iter()
                .any(|account| account.host == id && account.service == service)
            {
                forget(host, &id)?;
            }
            Ok(Value::Null)
        }
        "credential" => {
            let at = args.host.unwrap_or_default();
            Ok(credential(host, service, &at).map_or(
                Value::Null,
                |(username, password)| json!({ "username": username, "password": password }),
            ))
        }
        _ => Err(Error::new("plugin.extension.unsupported").with("method", method)),
    }
}

#[cfg(test)]
#[path = "accounts_test.rs"]
mod tests;
