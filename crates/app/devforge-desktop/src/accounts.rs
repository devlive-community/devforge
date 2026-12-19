//! Accounts: the user's sign-ins to services (GitHub, a GitLab of their own, and so on), kept
//! by the plugins that know the services, listed and added on the Accounts settings page, and
//! lent to other plugins that need to reach the services (git fetching and pushing, say).
//!
//! A plugin offers accounts for a service by contributing to [`ACCOUNT_POINT`] with code:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.account"]]
//! id = "github"
//! title = "account.github"   # a message of the plugin naming the service
//! impl = "accounts"
//! host = "github.com"        # optional: the service's address, asked when left out
//! ```
//!
//! The core calls the code with these methods, each given the provider's `id` as `service`:
//! - `accounts` → `[{id, host, login}]`: the accounts signed in;
//! - `signInMethods` (`{host}`) → `{device, tokenPage}`: whether it signs in with a code shown
//!   to the user (a device sign-in), and the page where a token is made, if any;
//! - `deviceStart` (`{host}`) → `{session, userCode, verificationUri, interval, expiresIn}`;
//! - `devicePoll` (`{session}`) → `{status}`: `pending`, `slowDown`, `denied`, `expired`, or
//!   `done` with `account`;
//! - `tokenSignIn` (`{host, token}`) → the account, once the token is checked;
//! - `signOut` (`{id}`);
//! - `credential` (`{host}`) → `{username, password}`, or null with no account for the host.
//!
//! The page asks `accounts/providers` and `accounts/list`, and `accounts/call`
//! (`{provider, method, params}`) for the sign-in methods above. Plugins with the permission
//! `accounts = ["credentials"]` ask `accounts/credential` (`{host}`) for what reaches a host.

use std::sync::{Arc, OnceLock, RwLock};

use devforge_base::{Error, PluginId, Result};
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::sessions::{from_value, to_value};

/// The platform's extension point for account providers.
pub const ACCOUNT_POINT: &str = "org.devlive.devforge.platform.account";
/// The methods of a provider the page may call through `accounts/call`.
pub const PAGE_METHODS: [&str; 5] = [
    "signInMethods",
    "deviceStart",
    "devicePoll",
    "tokenSignIn",
    "signOut",
];

/// A contributed provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderDef {
    pub plugin: PluginId,
    /// `<plugin>.<id>`.
    pub id: String,
    /// The `id` as the plugin named it.
    pub service: String,
    pub title: String,
    pub implementation: String,
    /// The service's address; the user gives one when there is none.
    pub host: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Payload {
    id: String,
    title: String,
    #[serde(rename = "impl")]
    implementation: String,
    #[serde(default)]
    host: Option<String>,
}

/// An `account` extension of `plugin`.
pub fn provider_def(plugin: &PluginId, payload: &Value) -> Result<ProviderDef> {
    let parsed: Payload = serde_json::from_value(payload.clone()).map_err(|e| {
        Error::new("plugin.contribution.invalid")
            .with("plugin", plugin.as_str())
            .with("contribution", ACCOUNT_POINT)
            .with("reason", e.to_string())
    })?;
    Ok(ProviderDef {
        plugin: plugin.clone(),
        id: format!("{plugin}.{}", parsed.id),
        service: parsed.id,
        title: parsed.title,
        implementation: parsed.implementation,
        host: parsed.host.filter(|host| !host.is_empty()),
    })
}

/// A provider as the page lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderInfo {
    pub id: String,
    pub plugin: PluginId,
    pub title: String,
    pub host: Option<String>,
}

/// An account, as its provider gives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: String,
    pub host: String,
    pub login: String,
}

/// An account as the page lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListedAccount {
    pub provider: String,
    #[serde(flatten)]
    pub account: Account,
}

/// What reaches a host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credential {
    pub username: String,
    pub password: String,
}

type Caller = dyn Fn(&PluginId, &str, &str, &Value) -> Result<Value> + Send + Sync;

#[derive(Default)]
pub struct Accounts {
    defs: RwLock<Vec<ProviderDef>>,
    caller: OnceLock<Box<Caller>>,
}

impl std::fmt::Debug for Accounts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Accounts")
            .field("defs", &self.defs)
            .finish_non_exhaustive()
    }
}

/// A host as given: `https://git.example.com/` is `git.example.com`.
pub fn bare_host(host: &str) -> String {
    let host = host.trim();
    let host = host
        .strip_prefix("https://")
        .or_else(|| host.strip_prefix("http://"))
        .unwrap_or(host);
    host.trim_end_matches('/').to_ascii_lowercase()
}

impl Accounts {
    /// How providers' code is reached; set once.
    pub fn set_caller(
        &self,
        caller: impl Fn(&PluginId, &str, &str, &Value) -> Result<Value> + Send + Sync + 'static,
    ) {
        let _ = self.caller.set(Box::new(caller));
    }

    pub fn add(&self, def: ProviderDef) {
        let mut defs = self.defs.write().unwrap_or_else(|p| p.into_inner());
        defs.retain(|known| known.id != def.id);
        defs.push(def);
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        self.defs
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|d| &d.plugin != plugin);
    }

    fn defs(&self) -> Vec<ProviderDef> {
        self.defs.read().unwrap_or_else(|p| p.into_inner()).clone()
    }

    fn call(&self, def: &ProviderDef, method: &str, mut args: Value) -> Result<Value> {
        let caller = self
            .caller
            .get()
            .ok_or_else(|| Error::new("accounts.unavailable"))?;
        if let Some(object) = args.as_object_mut() {
            object.insert("service".into(), json!(def.service));
        }
        caller(&def.plugin, &def.implementation, method, &args)
    }

    fn invalid(def: &ProviderDef, reason: impl ToString) -> Error {
        Error::new("accounts.answer-invalid")
            .with("plugin", def.plugin.as_str())
            .with("reason", reason.to_string())
    }

    /// The providers, in the order their plugins loaded.
    pub fn providers(&self) -> Vec<ProviderInfo> {
        self.defs()
            .into_iter()
            .map(|def| ProviderInfo {
                id: def.id,
                plugin: def.plugin,
                title: def.title,
                host: def.host,
            })
            .collect()
    }

    /// Every provider's accounts; a provider that fails is left out.
    pub fn list(&self) -> Vec<ListedAccount> {
        let mut all = Vec::new();
        for def in self.defs() {
            let answer = self.call(&def, "accounts", json!({})).and_then(|answer| {
                serde_json::from_value::<Vec<Account>>(answer).map_err(|e| Self::invalid(&def, e))
            });
            match answer {
                Ok(accounts) => all.extend(accounts.into_iter().map(|account| ListedAccount {
                    provider: def.id.clone(),
                    account,
                })),
                Err(error) => {
                    tracing::warn!(plugin = %def.plugin, %error, "accounts were not listed");
                }
            }
        }
        all
    }

    /// Calls `method` of `provider` for the page.
    pub fn call_for_page(&self, provider: &str, method: &str, params: Value) -> Result<Value> {
        if !PAGE_METHODS.contains(&method) {
            return Err(Error::new("accounts.method-unknown").with("method", method));
        }
        let def = self
            .defs()
            .into_iter()
            .find(|def| def.id == provider)
            .ok_or_else(|| Error::new("accounts.unknown").with("provider", provider))?;
        let mut params = if params.is_object() {
            params
        } else {
            json!({})
        };
        if let Some(host) = params.get("host").and_then(Value::as_str) {
            params["host"] = json!(bare_host(host));
        }
        self.call(&def, method, params)
    }

    /// What reaches `host`, from the first provider with an account there.
    pub fn credential(&self, host: &str) -> Result<Option<Credential>> {
        let host = bare_host(host);
        for def in self.defs() {
            let answer = match self.call(&def, "credential", json!({ "host": host })) {
                Ok(answer) => answer,
                Err(error) => {
                    tracing::warn!(plugin = %def.plugin, %error, "no credential from a provider");
                    continue;
                }
            };
            if answer.is_null() {
                continue;
            }
            let credential: Credential =
                serde_json::from_value(answer).map_err(|e| Self::invalid(&def, e))?;
            return Ok(Some(credential));
        }
        Ok(None)
    }

    /// Answers a plugin's `accounts/credential`.
    pub fn plugin_request(&self, params: Value) -> Result<Value> {
        let CredentialParams { host } = from_value(params)?;
        Ok(self
            .credential(&host)?
            .map_or(Value::Null, |credential| json!(credential)))
    }

    /// Adds the `accounts/*` methods to `router`.
    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let this = Arc::clone(self);
        router.request("accounts/providers", move |_params, _context| {
            to_value(&this.providers())
        })?;
        let this = Arc::clone(self);
        router.request("accounts/list", move |_params, _context| {
            to_value(&this.list())
        })?;
        let this = Arc::clone(self);
        router.request("accounts/call", move |params, _context| {
            let CallParams {
                provider,
                method,
                params,
            } = from_value(params)?;
            this.call_for_page(&provider, &method, params)
        })?;
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
struct CallParams {
    provider: String,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Debug, Deserialize)]
struct CredentialParams {
    host: String,
}

#[cfg(test)]
#[path = "accounts_test.rs"]
mod tests;
