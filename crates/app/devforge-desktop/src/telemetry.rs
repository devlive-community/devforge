//! Anonymous usage statistics and crash reports (see `devforge-telemetry`), both off until the
//! user agrees.
//!
//! The service is set when the distribution is built (`DEVFORGE_TELEMETRY_URL`); a build
//! without one collects nothing and never asks. With one, the first start asks once
//! (the first page to call `telemetry/claim` asks, and answers with `telemetry/answer`); the settings
//! `telemetry.usage` and `telemetry.crashes` hold the answers. Usage is counted for commands of
//! the platform and bundled plugins and for start-up time, written to the spool once a day and
//! at exit, and sent hourly; crash reports are written by a panic hook and sent at the next
//! hourly round, or deleted if crash reports are not agreed to. Turning usage off forgets what
//! was recorded and replaces the installation id. Whether the user was asked, the installation
//! id and when the period began are kept in the app store; waiting reports are files (a panic
//! hook cannot safely use the database).

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;

use devforge_base::{Error, PluginId, Result};
use devforge_download::HttpRequest;
use devforge_plugin_manager::{Origin, PluginRegistry};
use devforge_protocol::Router;
use devforge_store::rusqlite::{OptionalExtension, params};
use devforge_store::{Migration, Store, sql_error};
use devforge_telemetry::{
    CRASHES, Meta, Recorder, Spool, Upload, UsageReport, installation_id, send_pending,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::downloads::Downloads;
use crate::marketplace::now_ms;
use crate::sessions::{from_value, to_value};
use crate::settings::SettingsService;

const USAGE: &str = "usage";
const SECTION: &str = "telemetry";
const DAY_MS: u64 = 24 * 60 * 60 * 1000;
const EVERY: Duration = Duration::from_secs(60 * 60);
const NAMESPACE: &str = "telemetry";
const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    sql: "CREATE TABLE telemetry (
              id INTEGER PRIMARY KEY CHECK (id = 1),
              state TEXT NOT NULL
          );",
}];

/// What is kept between runs (one row, as JSON): whether the user was asked, and the
/// installation id.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stored {
    asked: bool,
    installation: String,
    /// When the usage now recorded began.
    since_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TelemetryView {
    /// Whether this build has a telemetry service.
    pub configured: bool,
    pub asked: bool,
    pub usage: bool,
    pub crashes: bool,
}

/// Sends reports to the telemetry service through the network settings.
struct HttpUpload {
    service: String,
    downloads: Arc<Downloads>,
}

impl Upload for HttpUpload {
    fn send(&self, kind: &str, body: &[u8]) -> Result<()> {
        let url = format!("{}/v1/{kind}", self.service.trim_end_matches('/'));
        let request = HttpRequest {
            method: "POST".to_string(),
            url: url.clone(),
            headers: vec![("content-type".to_string(), "application/json".to_string())],
            body: Some(body.to_vec()),
            ..Default::default()
        };
        let response = self.downloads.downloader()?.send(&request, 64 * 1024)?;
        if (200..300).contains(&response.status) {
            Ok(())
        } else {
            Err(Error::new("telemetry.rejected").with("status", response.status.to_string()))
        }
    }
}

pub struct Telemetry {
    recorder: Arc<Recorder>,
    settings: Arc<SettingsService>,
    store: Arc<Store>,
    upload: Option<Arc<dyn Upload>>,
    dir: OnceLock<PathBuf>,
    stored: Mutex<Stored>,
    meta: RwLock<Meta>,
    /// Whether a page has taken on asking the user this run.
    claimed: std::sync::atomic::AtomicBool,
}

impl std::fmt::Debug for Telemetry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Telemetry")
            .field("configured", &self.upload.is_some())
            .finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Telemetry {
    /// `upload` is where reports go; `None` (no service) collects nothing.
    pub fn new(
        settings: Arc<SettingsService>,
        store: Arc<Store>,
        upload: Option<Arc<dyn Upload>>,
    ) -> Result<Self> {
        store.migrate(NAMESPACE, MIGRATIONS)?;
        let stored = store
            .with(|db| {
                db.query_row("SELECT state FROM telemetry WHERE id = 1", [], |row| {
                    row.get::<_, String>(0)
                })
                .optional()
                .map_err(|e| sql_error(&e))
            })
            .unwrap_or_else(|error| {
                tracing::warn!(code = error.code(), %error, "the telemetry state is unreadable");
                None
            })
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Ok(Self {
            recorder: Arc::new(Recorder::default()),
            settings,
            store,
            upload,
            dir: OnceLock::new(),
            stored: Mutex::new(stored),
            meta: RwLock::new(Meta::current(env!("CARGO_PKG_VERSION"), "en")),
            claimed: std::sync::atomic::AtomicBool::new(false),
        })
    }

    /// The service the build names, sent through the network settings.
    pub fn built_in(
        settings: Arc<SettingsService>,
        store: Arc<Store>,
        downloads: Arc<Downloads>,
    ) -> Result<Self> {
        let upload = option_env!("DEVFORGE_TELEMETRY_URL")
            .filter(|u| !u.is_empty())
            .map(|service| {
                Arc::new(HttpUpload {
                    service: service.to_string(),
                    downloads,
                }) as Arc<dyn Upload>
            });
        Self::new(settings, store, upload)
    }

    pub fn recorder(&self) -> &Arc<Recorder> {
        &self.recorder
    }

    /// Whether the calling page should ask the user now: once per run, until answered.
    pub fn claim(&self) -> bool {
        self.upload.is_some()
            && !lock(&self.stored).asked
            && !self.claimed.swap(true, std::sync::atomic::Ordering::SeqCst)
    }

    /// The product facts reports carry.
    pub fn set_meta(&self, meta: Meta) {
        *self
            .meta
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = meta;
    }

    fn meta(&self) -> Meta {
        self.meta
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn spool(&self) -> Option<Spool> {
        self.dir.get().map(|dir| Spool::new(dir.join("spool")))
    }

    fn flag(&self, key: &str) -> bool {
        self.upload.is_some()
            && self
                .settings
                .settings()
                .get(&format!("{SECTION}.{key}"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
    }

    pub fn view(&self) -> TelemetryView {
        TelemetryView {
            configured: self.upload.is_some(),
            asked: lock(&self.stored).asked,
            usage: self.flag("usage"),
            crashes: self.flag("crashes"),
        }
    }

    fn save(&self, stored: &Stored) {
        let text = serde_json::to_string(stored).unwrap_or_default();
        let saved = self.store.with(|db| {
            db.execute(
                "INSERT INTO telemetry (id, state) VALUES (1, ?1)
                 ON CONFLICT(id) DO UPDATE SET state = ?1",
                params![text],
            )
            .map(|_| ())
            .map_err(|e| sql_error(&e))
        });
        if let Err(error) = saved {
            tracing::warn!(code = error.code(), %error, "the telemetry state was not saved");
        }
    }

    /// Where waiting reports are kept; installs the panic hook that writes crash reports there.
    pub fn set_dir(&self, dir: PathBuf) {
        if self.dir.set(dir).is_ok()
            && self.upload.is_some()
            && let Some(spool) = self.spool()
        {
            devforge_telemetry::install_panic_hook(spool, self.meta(), now_ms);
        }
        self.apply();
    }

    /// Follows the settings: starts or stops recording, and forgets what is no longer
    /// agreed to.
    fn apply(&self) {
        let usage = self.flag("usage");
        let was = self.recorder.enabled();
        self.recorder.set_enabled(usage);
        if let Some(spool) = self.spool() {
            if !usage {
                spool.clear(USAGE);
            }
            if !self.flag("crashes") {
                spool.clear(CRASHES);
            }
        }
        let mut stored = lock(&self.stored);
        let fresh = usage && (!was || stored.installation.is_empty());
        if !usage && !stored.installation.is_empty() {
            stored.installation = String::new();
        }
        if fresh && stored.installation.is_empty() {
            stored.installation = installation_id();
            stored.since_ms = now_ms();
        }
        let snapshot = stored.clone();
        drop(stored);
        self.save(&snapshot);
    }

    /// The usage report as it would be sent now.
    pub fn preview(&self) -> UsageReport {
        let (counters, histograms) = self.recorder.peek();
        let stored = lock(&self.stored).clone();
        UsageReport {
            schema: 1,
            installation: stored.installation,
            meta: self.meta(),
            from_ms: stored.since_ms,
            to_ms: now_ms(),
            counters,
            histograms,
        }
    }

    /// Writes what was recorded to the spool when a day has passed, or `now` if asked.
    pub fn flush(&self, force: bool) {
        let Some(spool) = self.spool() else { return };
        let since = lock(&self.stored).since_ms;
        let now = now_ms();
        if !force && now.saturating_sub(since) < DAY_MS {
            return;
        }
        let report = self.preview();
        if self.recorder.take().is_none() {
            return;
        }
        let written = serde_json::to_vec(&report)
            .map_err(|e| Error::new("telemetry.io").with("reason", e.to_string()))
            .and_then(|body| spool.put(USAGE, &body, now));
        if let Err(error) = written {
            tracing::info!(code = error.code(), %error, "a usage report was not kept");
        }
        spool.prune(60);
        let mut stored = lock(&self.stored);
        stored.since_ms = now;
        let snapshot = stored.clone();
        drop(stored);
        self.save(&snapshot);
    }

    /// Sends the waiting reports that are agreed to; returns how many were sent.
    pub fn send(&self) -> Result<usize> {
        let (Some(upload), Some(spool)) = (&self.upload, self.spool()) else {
            return Ok(0);
        };
        let usage = self.flag("usage");
        let crashes = self.flag("crashes");
        send_pending(&spool, upload.as_ref(), |kind| match kind {
            USAGE => usage,
            CRASHES => crashes,
            _ => false,
        })
    }

    /// Records the answer to the first-start question.
    pub fn answer(&self, usage: bool, crashes: bool) -> Result<TelemetryView> {
        self.settings
            .set(&format!("{SECTION}.usage"), json!(usage))?;
        self.settings
            .set(&format!("{SECTION}.crashes"), json!(crashes))?;
        let mut stored = lock(&self.stored);
        stored.asked = true;
        let snapshot = stored.clone();
        drop(stored);
        self.save(&snapshot);
        self.apply();
        Ok(self.view())
    }

    /// Counts commands of the platform and bundled plugins, and follows the settings.
    pub fn observe(
        self: &Arc<Self>,
        commands: &devforge_core::CommandRegistry,
        plugins: Arc<PluginRegistry>,
    ) {
        let recorder = Arc::clone(&self.recorder);
        commands.observe(Arc::new(move |id: &str, plugin: &PluginId| {
            if !recorder.enabled() {
                return;
            }
            let ours = plugin.as_str() == crate::i18n::PLATFORM
                || plugins
                    .get(plugin)
                    .is_some_and(|record| record.origin == Origin::Bundled);
            if ours {
                recorder.count(&format!("command.{id}"));
            }
        }));
        let this = Arc::downgrade(self);
        self.settings.observe_keys(move |keys| {
            if keys.iter().any(|k| k.starts_with("telemetry."))
                && let Some(this) = this.upgrade()
            {
                this.apply();
            }
        });
    }

    /// Writes reports and sends them every hour.
    pub fn start(self: &Arc<Self>) {
        if self.upload.is_none() {
            return;
        }
        let this = Arc::downgrade(self);
        let started = std::thread::Builder::new()
            .name("telemetry".into())
            .spawn(move || {
                while let Some(telemetry) = this.upgrade() {
                    telemetry.flush(false);
                    if let Err(error) = telemetry.send() {
                        tracing::debug!(
                            code = error.code(),
                            "telemetry reports wait for the next round"
                        );
                    }
                    drop(telemetry);
                    std::thread::sleep(EVERY);
                }
            });
        if let Err(error) = started {
            tracing::warn!(%error, "telemetry reports will not be sent this run");
        }
    }

    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let this = Arc::clone(self);
        router.request("telemetry/state", move |_params, _context| {
            to_value(&this.view())
        })?;
        let this = Arc::clone(self);
        router.request("telemetry/claim", move |_params, _context| {
            Ok(Value::Bool(this.claim()))
        })?;
        let this = Arc::clone(self);
        router.request("telemetry/answer", move |params, _context| {
            let Answer { usage, crashes } = from_value(params)?;
            to_value(&this.answer(usage, crashes)?)
        })?;
        let this = Arc::clone(self);
        router.request("telemetry/preview", move |_params, _context| {
            to_value(&this.preview())
        })?;
        Ok(())
    }
}

#[derive(Deserialize)]
struct Answer {
    usage: bool,
    crashes: bool,
}

#[cfg(test)]
#[path = "telemetry_test.rs"]
mod tests;
