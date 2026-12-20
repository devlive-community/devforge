//! Application updates (see `devforge-updater`): checking the release repository on the
//! user's channel, downloading and staging a release, and putting it in place at a restart.
//!
//! The release repository is set when the distribution is built (`DEVFORGE_UPDATE_URL` and
//! the trusted root JSON `DEVFORGE_UPDATE_ROOT`); a build without one never checks. Settings
//! (`updates`): `channel` (stable, beta, nightly) and `checkAutomatically` (at start and every
//! twelve hours). Downloading and restarting are always the user's choice.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;

use devforge_base::{Error, Result};
use devforge_protocol::Router;
use devforge_updater::{
    Applied, Channel, Installation, Release, UpdateClient, apply, current_target, stage,
};
use semver::Version;
use serde::Serialize;
use serde_json::{Value, json};

use crate::downloads::Downloads;
use crate::marketplace::{now_ms, repository_fetch};
use crate::sessions::{Windows, to_value};
use crate::settings::SettingsService;

/// What pages hear when the update state changed.
pub const CHANGED: &str = "update/changed";
/// Asks a window to show the updates settings.
pub const OPEN: &str = "update/open";
const SECTION: &str = "updates";
/// How long after start the first automatic check waits, and how often it repeats.
const FIRST: Duration = Duration::from_secs(30);
const EVERY: Duration = Duration::from_secs(12 * 60 * 60);

/// Where releases come from: a repository address (`http(s)://` or a folder) and the root
/// trusted for it.
#[derive(Debug, Clone)]
pub struct Source {
    pub url: String,
    pub root: Vec<u8>,
}

impl Source {
    /// The one the build names, if it names one.
    pub fn built_in() -> Option<Self> {
        let url = option_env!("DEVFORGE_UPDATE_URL").filter(|u| !u.is_empty())?;
        let root = option_env!("DEVFORGE_UPDATE_ROOT").filter(|r| !r.is_empty())?;
        Some(Self {
            url: url.to_string(),
            root: root.as_bytes().to_vec(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Status {
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    /// Downloaded and staged: a restart puts it in place.
    Ready,
    Failed {
        code: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateView {
    pub current: String,
    /// Whether this build has a release repository.
    pub configured: bool,
    /// Whether this installation can update itself (not a build folder or a package
    /// manager's install).
    pub supported: bool,
    pub status: Status,
    pub release: Option<Release>,
    pub checked_ms: Option<u64>,
}

struct State {
    status: Status,
    release: Option<Release>,
    staged: Option<PathBuf>,
    checked_ms: Option<u64>,
}

/// What the application does to put a staged update in place: restart, or quit for the
/// installer.
pub type Restart = Box<dyn Fn(Applied) + Send + Sync>;

pub struct Updater {
    downloads: Arc<Downloads>,
    settings: Arc<SettingsService>,
    source: Option<Source>,
    current: RwLock<Version>,
    installation: RwLock<Installation>,
    cache: OnceLock<PathBuf>,
    /// Held while the repository is read, so checks and downloads do not overlap.
    client: Mutex<Option<UpdateClient>>,
    state: Mutex<State>,
    windows: OnceLock<Arc<Windows>>,
    restart: OnceLock<Restart>,
}

impl std::fmt::Debug for Updater {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Updater")
            .field("source", &self.source.as_ref().map(|s| &s.url))
            .finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Updater {
    pub fn new(
        downloads: Arc<Downloads>,
        settings: Arc<SettingsService>,
        source: Option<Source>,
    ) -> Self {
        Self {
            downloads,
            settings,
            source,
            current: RwLock::new(
                Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version::new(0, 0, 0)),
            ),
            installation: RwLock::new(Installation::Unmanaged),
            cache: OnceLock::new(),
            client: Mutex::new(None),
            state: Mutex::new(State {
                status: Status::Idle,
                release: None,
                staged: None,
                checked_ms: None,
            }),
            windows: OnceLock::new(),
            restart: OnceLock::new(),
        }
    }

    /// The version running, as the distribution numbers it.
    pub fn set_current(&self, version: Version) {
        *self
            .current
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = version;
    }

    pub fn set_installation(&self, installation: Installation) {
        *self
            .installation
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = installation;
    }

    /// Where checked metadata and downloaded releases are kept.
    pub fn set_cache(&self, dir: PathBuf) {
        let _ = self.cache.set(dir);
    }

    pub fn set_windows(&self, windows: Arc<Windows>) {
        let _ = self.windows.set(windows);
    }

    pub fn set_restart(&self, restart: Restart) {
        let _ = self.restart.set(restart);
    }

    fn channel(&self) -> Channel {
        self.settings
            .settings()
            .get(&format!("{SECTION}.channel"))
            .and_then(|v| v.as_str().and_then(Channel::parse))
            .unwrap_or_default()
    }

    fn automatic(&self) -> bool {
        self.settings
            .settings()
            .get(&format!("{SECTION}.checkAutomatically"))
            .and_then(|v| v.as_bool())
            .unwrap_or(true)
    }

    fn installation(&self) -> Installation {
        self.installation
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn current(&self) -> Version {
        self.current
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn view(&self) -> UpdateView {
        let state = lock(&self.state);
        UpdateView {
            current: self.current().to_string(),
            configured: self.source.is_some(),
            supported: self.installation().format().is_some(),
            status: state.status.clone(),
            release: state.release.clone(),
            checked_ms: state.checked_ms,
        }
    }

    fn set_status(&self, status: Status) {
        lock(&self.state).status = status;
        self.tell();
    }

    fn tell(&self) {
        if let Some(windows) = self.windows.get() {
            windows.notify_all(CHANGED, json!(self.view()));
        }
    }

    fn failed(&self, error: &Error) {
        tracing::info!(code = error.code(), %error, "updates are unavailable now");
        self.set_status(Status::Failed {
            code: error.code().to_string(),
        });
    }

    fn with_client<T>(&self, run: impl FnOnce(&mut UpdateClient) -> Result<T>) -> Result<T> {
        let source = self
            .source
            .as_ref()
            .ok_or_else(|| Error::new("update.not-configured"))?;
        let mut client = lock(&self.client);
        if client.is_none() {
            let cache = self.cache.get().map(|dir| dir.join("metadata"));
            *client = Some(UpdateClient::new(
                &source.root,
                repository_fetch(&source.url, &self.downloads),
                cache,
                now_ms,
            )?);
        }
        match client.as_mut() {
            Some(client) => run(client),
            None => Err(Error::new("update.not-configured")),
        }
    }

    /// Reads the release repository and says whether a newer release is on offer. A release
    /// already downloaded stays ready unless a newer one appeared.
    pub fn check(&self) -> UpdateView {
        self.set_status(Status::Checking);
        let current = self.current();
        let channel = self.channel();
        match self.with_client(|client| client.check(channel, &current, &current_target())) {
            Ok(found) => {
                let mut state = lock(&self.state);
                state.checked_ms = Some(now_ms());
                let same = found.is_some() && state.release == found && state.staged.is_some();
                if !same {
                    state.staged = None;
                }
                state.status = match (&found, same) {
                    (None, _) => Status::UpToDate,
                    (Some(_), true) => Status::Ready,
                    (Some(_), false) => Status::Available,
                };
                state.release = found;
                drop(state);
                self.tell();
            }
            Err(error) => self.failed(&error),
        }
        self.view()
    }

    /// Downloads the release on offer, checks it and stages it for the restart.
    pub fn download(&self) -> Result<UpdateView> {
        let release = lock(&self.state)
            .release
            .clone()
            .ok_or_else(|| Error::new("update.none"))?;
        if self.installation().format() != Some(release.format) {
            return Err(Error::new("update.unsupported"));
        }
        self.set_status(Status::Downloading);
        let dir = self
            .cache
            .get()
            .cloned()
            .unwrap_or_else(|| std::env::temp_dir().join("devforge-updates"))
            .join("releases");
        let staged = self
            .with_client(|client| client.download(&release))
            .and_then(|bytes| stage(&release, &bytes, &dir));
        match staged {
            Ok(staged) => {
                let mut state = lock(&self.state);
                state.staged = Some(staged);
                state.status = Status::Ready;
                drop(state);
                self.tell();
                Ok(self.view())
            }
            Err(error) => {
                self.failed(&error);
                Err(error)
            }
        }
    }

    /// Puts the staged release in place and restarts (or quits for the installer).
    pub fn restart(&self) -> Result<()> {
        let staged = lock(&self.state)
            .staged
            .clone()
            .ok_or_else(|| Error::new("update.not-ready"))?;
        let applied = apply(&self.installation(), &staged)?;
        tracing::info!(?applied, "an update was put in place");
        if let Some(restart) = self.restart.get() {
            restart(applied);
        }
        Ok(())
    }

    /// Checks shortly after start and every twelve hours, while the settings ask for it.
    pub fn start(self: &Arc<Self>) {
        if self.source.is_none() {
            return;
        }
        let this = Arc::downgrade(self);
        let started = std::thread::Builder::new()
            .name("updates".into())
            .spawn(move || {
                std::thread::sleep(FIRST);
                while let Some(updater) = this.upgrade() {
                    let busy = matches!(
                        lock(&updater.state).status,
                        Status::Downloading | Status::Ready
                    );
                    if updater.automatic() && !busy {
                        updater.check();
                    }
                    drop(updater);
                    std::thread::sleep(EVERY);
                }
            });
        if let Err(error) = started {
            tracing::warn!(%error, "updates will be checked only when asked");
        }
    }

    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let this = Arc::clone(self);
        router.request("update/state", move |_params, _context| {
            to_value(&this.view())
        })?;
        let this = Arc::clone(self);
        router.request("update/check", move |_params, _context| {
            to_value(&this.check())
        })?;
        let this = Arc::clone(self);
        router.request("update/download", move |_params, _context| {
            to_value(&this.download()?)
        })?;
        let this = Arc::clone(self);
        router.request("update/restart", move |_params, _context| {
            this.restart()?;
            Ok(Value::Null)
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "updater_test.rs"]
mod tests;
