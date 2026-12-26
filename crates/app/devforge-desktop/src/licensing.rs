//! The edition the IDE runs as, and activating a license.
//!
//! The open-source build always runs as the Community edition: it has no activation. A
//! distribution that sells editions installs a [`LicenseActivation`] ([`Licensing::set_activation`]):
//! its entitlements decide what plugins may run, and the steps it offers ([`Step`]) are what the
//! license dialog shows. The dialog speaks one protocol to every activation, through
//! `license/call {method, params}`; methods by step:
//!
//! - `account`: `signIn.start` → `{session, userCode, verificationUri, interval, expiresIn}`;
//!   `signIn.poll {session}` → `{status: pending|slowDown|done|denied|expired}`;
//!   `licenses` → `{licenses: [{licenseId, edition, holder, seats, used, expiresAt?}]}`;
//!   `lease {licenseId}`; `signOut`.
//! - `trial`: `trial` (needs the account signed in).
//! - `key`: `key {key}`.
//! - `file`: `file {path}` (the page asks `license/pickFile` for the path).
//! - `offline`: `offline.request {licenseId?}` → `{request}`; `offline.response {response}`.
//! - `deactivate`: `deactivate` → `{notice?}`: a text for the user to hand to the portal.
//!
//! Errors are the activation's own codes (`license.*`), which the app translates. After any call
//! that changed the license, plugins are loaded and unloaded to match it and pages hear
//! `license/changed` with the new [`LicenseView`].

use std::sync::{Arc, RwLock};

use devforge_base::{Error, Result};
use devforge_plugin_manager::{EntitlementProvider, LicenseInfo};
use devforge_plugin_manifest::Edition;
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::plugins::Plugins;
use crate::projects::Shell;
use crate::sessions::{Windows, from_value};

/// What pages hear when the license changed.
pub const CHANGED: &str = "license/changed";
/// What a window hears to open the license dialog.
pub const OPEN: &str = "license/open";

/// A way to activate (or to stop) that the dialog offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Step {
    Account,
    Trial,
    Key,
    File,
    Offline,
    Deactivate,
}

impl Step {
    /// The step method `method` belongs to; `None` for a method of no step.
    pub fn of(method: &str) -> Option<Self> {
        Some(match method {
            "signIn.start" | "signIn.poll" | "licenses" | "lease" | "signOut" => Self::Account,
            "trial" => Self::Trial,
            "key" => Self::Key,
            "file" => Self::File,
            "offline.request" | "offline.response" => Self::Offline,
            "deactivate" => Self::Deactivate,
            _ => return None,
        })
    }
}

/// A distribution's licensing: what the license grants, and the steps to change it.
pub trait LicenseActivation: Send + Sync {
    /// What the license held now grants; asked again after every call.
    fn entitlements(&self) -> Arc<dyn EntitlementProvider>;
    /// The license key held, which the plugin repository's download service gives an edition's
    /// plugins for. `None` without one.
    fn download_key(&self) -> Option<String> {
        None
    }
    /// The steps offered.
    fn steps(&self) -> Vec<Step>;
    /// Runs `method` (of an offered step) with `params`.
    fn call(&self, method: &str, params: &Value) -> Result<Value>;
}

/// The license as pages show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LicenseView {
    pub edition: Edition,
    pub licensee: Option<String>,
    /// Unix milliseconds.
    pub expires_ms: Option<u64>,
    /// Empty when nothing can be activated (the open-source build).
    pub steps: Vec<Step>,
}

#[derive(Deserialize)]
struct CallParams {
    method: String,
    #[serde(default)]
    params: Value,
}

type Listener = Box<dyn Fn(&LicenseView) + Send + Sync>;

pub struct Licensing {
    plugins: Arc<Plugins>,
    shell: Arc<dyn Shell>,
    activation: RwLock<Option<Arc<dyn LicenseActivation>>>,
    /// What plugins were last made to follow.
    applied: RwLock<Option<LicenseInfo>>,
    listeners: RwLock<Vec<Listener>>,
}

impl std::fmt::Debug for Licensing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Licensing")
            .field("active", &self.activation().is_some())
            .finish_non_exhaustive()
    }
}

impl Licensing {
    pub fn new(plugins: Arc<Plugins>, shell: Arc<dyn Shell>) -> Self {
        Self {
            plugins,
            shell,
            activation: RwLock::new(None),
            applied: RwLock::new(None),
            listeners: RwLock::new(Vec::new()),
        }
    }

    fn activation(&self) -> Option<Arc<dyn LicenseActivation>> {
        self.activation
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// Installs the distribution's licensing, and applies what its license grants.
    pub fn set_activation(&self, activation: Arc<dyn LicenseActivation>) {
        *self.activation.write().unwrap_or_else(|p| p.into_inner()) = Some(Arc::clone(&activation));
        self.apply(&activation);
    }

    /// Calls `listener` with the license whenever it changed.
    pub fn observe(&self, listener: impl Fn(&LicenseView) + Send + Sync + 'static) {
        self.listeners
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .push(Box::new(listener));
    }

    /// The license key held (see [`LicenseActivation::download_key`]).
    pub fn download_key(&self) -> Option<String> {
        self.activation()?.download_key()
    }

    /// The license now.
    pub fn view(&self) -> LicenseView {
        let LicenseInfo {
            edition,
            licensee,
            expires_ms,
        } = self.plugins.registry().entitlements().license();
        LicenseView {
            edition,
            licensee,
            expires_ms,
            steps: self.activation().map(|a| a.steps()).unwrap_or_default(),
        }
    }

    /// Runs `method` of the activation. Errors: `license.activation.unavailable` without one,
    /// `license.method.unsupported` (`method`) for a method of no offered step.
    pub fn call(&self, method: &str, params: &Value) -> Result<Value> {
        let activation = self
            .activation()
            .ok_or_else(|| Error::new("license.activation.unavailable"))?;
        if !Step::of(method).is_some_and(|step| activation.steps().contains(&step)) {
            return Err(Error::new("license.method.unsupported").with("method", method));
        }
        let answer = activation.call(method, params);
        // Even a failed call may have changed the license (a lease that ended while renewing).
        self.refresh();
        answer
    }

    /// Makes plugins and pages follow the license if it changed since they last did: after a
    /// call, and when the activation saw it change by itself (a lease renewed in the
    /// background, a license that ended while the IDE ran).
    pub fn refresh(&self) {
        let Some(activation) = self.activation() else {
            return;
        };
        let now = activation.entitlements().license();
        let applied = self
            .applied
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        if applied.as_ref() != Some(&now) {
            self.apply(&activation);
        }
    }

    fn apply(&self, activation: &Arc<dyn LicenseActivation>) {
        let provider = activation.entitlements();
        *self.applied.write().unwrap_or_else(|p| p.into_inner()) = Some(provider.license());
        let report = self.plugins.apply_entitlements(provider);
        match report {
            Ok(report) if !report.problems.is_empty() => {
                tracing::warn!(problems = ?report.problems, "plugins did not all follow the license");
            }
            Err(error) => {
                tracing::warn!(code = error.code(), %error, "plugins did not follow the license");
            }
            Ok(_) => {}
        }
        let view = self.view();
        for listener in self
            .listeners
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
        {
            listener(&view);
        }
    }

    /// Tells every window when the license changed.
    pub fn tell(&self, windows: &Arc<Windows>) {
        let windows = Arc::downgrade(windows);
        self.observe(move |view| {
            if let Some(windows) = windows.upgrade() {
                windows.notify_all(CHANGED, json!(view));
            }
        });
    }

    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let this = Arc::clone(self);
        router.request("license/info", move |_params, _context| {
            Ok(json!(this.view()))
        })?;
        let this = Arc::clone(self);
        router.request("license/call", move |params, _context| {
            let CallParams { method, params } = from_value(params)?;
            this.call(&method, &params)
        })?;
        let this = Arc::clone(self);
        router.request("license/pickFile", move |_params, _context| {
            Ok(this
                .shell
                .pick_file(None)
                .map_or(Value::Null, |path| json!({ "path": path })))
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "licensing_test.rs"]
mod tests;
