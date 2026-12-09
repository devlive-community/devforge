//! Per-plugin performance attribution.
//!
//! [`MeasuredLoader`] wraps the runtime loader: loading and every call into a plugin
//! instance is timed and recorded per plugin and call kind in a [`PerfRecorder`]. Calls slower
//! than the thresholds are kept as [`SlowCall`]s and announced to a listener, so the IDE can
//! tell the user which plugin made something slow and offer to disable it. Runtimes may also
//! report a plugin's memory use.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use devforge_base::{PluginId, Result};
use devforge_ext::Scope;
use serde_json::Value;

use crate::lifecycle::{PluginInstance, PluginLoader};
use crate::registry::PluginRecord;

/// What a plugin was doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CallKind {
    /// Starting the runtime: compiling, instantiating, launching.
    Load,
    Activate,
    Deactivate,
    Command,
    Event,
    Extension,
    Service,
    ExportState,
    ImportState,
    MigrateSettings,
}

impl CallKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Load => "load",
            Self::Activate => "activate",
            Self::Deactivate => "deactivate",
            Self::Command => "command",
            Self::Event => "event",
            Self::Extension => "extension",
            Self::Service => "service",
            Self::ExportState => "exportState",
            Self::ImportState => "importState",
            Self::MigrateSettings => "migrateSettings",
        }
    }

    /// Whether the call is part of starting the plugin.
    pub fn is_startup(self) -> bool {
        matches!(self, Self::Load | Self::Activate | Self::MigrateSettings)
    }
}

/// Upper bounds of the histogram buckets in milliseconds; one more bucket holds the rest.
pub const BUCKETS_MS: [u64; 12] = [1, 2, 5, 10, 20, 50, 100, 200, 500, 1000, 2000, 5000];

/// Timing of one call kind of one plugin.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CallStats {
    pub count: u64,
    pub failures: u64,
    pub total: Duration,
    pub max: Duration,
    pub last: Duration,
    /// Calls per bucket of [`BUCKETS_MS`], plus the overflow bucket.
    pub buckets: [u64; BUCKETS_MS.len() + 1],
}

impl CallStats {
    fn add(&mut self, duration: Duration, ok: bool) {
        self.count += 1;
        if !ok {
            self.failures += 1;
        }
        self.total += duration;
        self.max = self.max.max(duration);
        self.last = duration;
        let index = BUCKETS_MS
            .iter()
            .position(|&bound| duration <= Duration::from_millis(bound))
            .unwrap_or(BUCKETS_MS.len());
        self.buckets[index] += 1;
    }

    pub fn mean(&self) -> Duration {
        u32::try_from(self.count)
            .ok()
            .filter(|&count| count > 0)
            .map_or(Duration::ZERO, |count| self.total / count)
    }

    /// The upper bound of the bucket holding the `p`-th percentile (0..=100); calls beyond
    /// the last bucket report the maximum.
    pub fn percentile(&self, p: u8) -> Duration {
        if self.count == 0 {
            return Duration::ZERO;
        }
        let rank = (self.count * u64::from(p.min(100))).div_ceil(100).max(1);
        let mut seen = 0;
        for (index, count) in self.buckets.iter().enumerate() {
            seen += count;
            if seen >= rank {
                return BUCKETS_MS.get(index).map_or(self.max, |&bound| {
                    Duration::from_millis(bound).min(self.max)
                });
            }
        }
        self.max
    }
}

/// Everything recorded for one plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginPerf {
    pub plugin: PluginId,
    pub calls: BTreeMap<CallKind, CallStats>,
    pub slow_calls: u64,
    /// Last memory use a runtime reported, in bytes.
    pub memory: Option<u64>,
}

impl PluginPerf {
    fn new(plugin: PluginId) -> Self {
        Self {
            plugin,
            calls: BTreeMap::new(),
            slow_calls: 0,
            memory: None,
        }
    }

    /// Time spent in the plugin, all calls together.
    pub fn total(&self) -> Duration {
        self.calls.values().map(|stats| stats.total).sum()
    }

    /// Time the last start took: loading plus activation.
    pub fn startup(&self) -> Duration {
        self.calls
            .iter()
            .filter(|(kind, _)| kind.is_startup())
            .map(|(_, stats)| stats.last)
            .sum()
    }
}

/// A call that took longer than its threshold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlowCall {
    pub plugin: PluginId,
    pub kind: CallKind,
    /// Command id, event topic or `implementation.method`.
    pub target: Option<String>,
    pub duration: Duration,
    pub threshold: Duration,
    pub at: SystemTime,
}

/// When a call counts as slow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PerfThresholds {
    /// Commands, events, extension calls and state hand-over.
    pub call: Duration,
    /// Loading and activation.
    pub startup: Duration,
}

impl Default for PerfThresholds {
    fn default() -> Self {
        Self {
            call: Duration::from_millis(100),
            startup: Duration::from_millis(500),
        }
    }
}

const SLOW_CALLS_KEPT: usize = 100;

type SlowListener = Box<dyn Fn(&SlowCall) + Send + Sync>;

/// Collects timings of all plugins. One per application.
pub struct PerfRecorder {
    thresholds: PerfThresholds,
    plugins: Mutex<BTreeMap<PluginId, PluginPerf>>,
    slow: Mutex<VecDeque<SlowCall>>,
    listener: Option<SlowListener>,
}

impl std::fmt::Debug for PerfRecorder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PerfRecorder")
            .field("thresholds", &self.thresholds)
            .finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

impl PerfRecorder {
    pub fn new(thresholds: PerfThresholds) -> Self {
        Self {
            thresholds,
            plugins: Mutex::new(BTreeMap::new()),
            slow: Mutex::new(VecDeque::new()),
            listener: None,
        }
    }

    /// Called for every slow call, on the thread that made it; keep it short.
    #[must_use]
    pub fn with_listener(mut self, listener: impl Fn(&SlowCall) + Send + Sync + 'static) -> Self {
        self.listener = Some(Box::new(listener));
        self
    }

    pub fn thresholds(&self) -> PerfThresholds {
        self.thresholds
    }

    /// Records one call.
    pub fn record(
        &self,
        plugin: &PluginId,
        kind: CallKind,
        target: Option<&str>,
        duration: Duration,
        ok: bool,
    ) {
        let threshold = if kind.is_startup() {
            self.thresholds.startup
        } else {
            self.thresholds.call
        };
        let slow = duration > threshold;
        {
            let mut plugins = lock(&self.plugins);
            let perf = plugins
                .entry(plugin.clone())
                .or_insert_with(|| PluginPerf::new(plugin.clone()));
            perf.calls.entry(kind).or_default().add(duration, ok);
            if slow {
                perf.slow_calls += 1;
            }
        }
        if !slow {
            return;
        }
        let call = SlowCall {
            plugin: plugin.clone(),
            kind,
            target: target.map(str::to_string),
            duration,
            threshold,
            at: SystemTime::now(),
        };
        tracing::info!(plugin = %plugin, kind = kind.name(), target, ms = duration.as_millis(), "slow plugin call");
        {
            let mut kept = lock(&self.slow);
            if kept.len() == SLOW_CALLS_KEPT {
                kept.pop_front();
            }
            kept.push_back(call.clone());
        }
        if let Some(listener) = &self.listener {
            listener(&call);
        }
    }

    /// Times `call` and records it.
    pub fn measure<T>(
        &self,
        plugin: &PluginId,
        kind: CallKind,
        target: Option<&str>,
        call: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let started = Instant::now();
        let result = call();
        self.record(plugin, kind, target, started.elapsed(), result.is_ok());
        result
    }

    /// The memory a runtime measured for `plugin`.
    pub fn record_memory(&self, plugin: &PluginId, bytes: u64) {
        lock(&self.plugins)
            .entry(plugin.clone())
            .or_insert_with(|| PluginPerf::new(plugin.clone()))
            .memory = Some(bytes);
    }

    pub fn plugin(&self, plugin: &PluginId) -> Option<PluginPerf> {
        lock(&self.plugins).get(plugin).cloned()
    }

    /// Every plugin, the most expensive first.
    pub fn report(&self) -> Vec<PluginPerf> {
        let mut all: Vec<PluginPerf> = lock(&self.plugins).values().cloned().collect();
        all.sort_by(|a, b| {
            b.total()
                .cmp(&a.total())
                .then_with(|| a.plugin.cmp(&b.plugin))
        });
        all
    }

    /// The most recent slow calls, oldest first.
    pub fn slow_calls(&self) -> Vec<SlowCall> {
        lock(&self.slow).iter().cloned().collect()
    }

    /// Drops what was recorded for `plugin`, e.g. after it was uninstalled.
    pub fn forget(&self, plugin: &PluginId) {
        lock(&self.plugins).remove(plugin);
        lock(&self.slow).retain(|call| &call.plugin != plugin);
    }
}

/// A loader whose plugins are timed.
pub struct MeasuredLoader {
    inner: Arc<dyn PluginLoader>,
    recorder: Arc<PerfRecorder>,
}

impl std::fmt::Debug for MeasuredLoader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MeasuredLoader").finish_non_exhaustive()
    }
}

impl MeasuredLoader {
    pub fn new(inner: Arc<dyn PluginLoader>, recorder: Arc<PerfRecorder>) -> Self {
        Self { inner, recorder }
    }
}

impl PluginLoader for MeasuredLoader {
    fn load(&self, record: &PluginRecord, scope: &Arc<Scope>) -> Result<Arc<dyn PluginInstance>> {
        let plugin = record.id().clone();
        let inner = self.recorder.measure(&plugin, CallKind::Load, None, || {
            self.inner.load(record, scope)
        })?;
        Ok(Arc::new(MeasuredInstance {
            plugin,
            inner,
            recorder: Arc::clone(&self.recorder),
        }))
    }
}

struct MeasuredInstance {
    plugin: PluginId,
    inner: Arc<dyn PluginInstance>,
    recorder: Arc<PerfRecorder>,
}

impl MeasuredInstance {
    fn measure<T>(
        &self,
        kind: CallKind,
        target: Option<&str>,
        call: impl FnOnce(&dyn PluginInstance) -> Result<T>,
    ) -> Result<T> {
        self.recorder
            .measure(&self.plugin, kind, target, || call(&*self.inner))
    }
}

impl PluginInstance for MeasuredInstance {
    fn activate(&self) -> Result<()> {
        self.measure(CallKind::Activate, None, |i| i.activate())
    }

    fn deactivate(&self) -> Result<()> {
        self.measure(CallKind::Deactivate, None, |i| i.deactivate())
    }

    fn export_state(&self) -> Result<Option<Value>> {
        self.measure(CallKind::ExportState, None, |i| i.export_state())
    }

    fn import_state(&self, state: &Value) -> Result<()> {
        self.measure(CallKind::ImportState, None, |i| i.import_state(state))
    }

    fn handle_command(&self, id: &str, args: &Value) -> Result<Value> {
        self.measure(CallKind::Command, Some(id), |i| i.handle_command(id, args))
    }

    fn handle_event(&self, topic: &str, event: &Value) -> Result<()> {
        self.measure(CallKind::Event, Some(topic), |i| {
            i.handle_event(topic, event)
        })
    }

    fn migrate_settings(&self, from: u32, to: u32, values: &Value) -> Result<Option<Value>> {
        self.measure(CallKind::MigrateSettings, None, |i| {
            i.migrate_settings(from, to, values)
        })
    }

    fn call_extension(&self, implementation: &str, method: &str, args: &Value) -> Result<Value> {
        let target = format!("{implementation}.{method}");
        self.measure(CallKind::Extension, Some(&target), |i| {
            i.call_extension(implementation, method, args)
        })
    }

    fn call_extension_within(
        &self,
        implementation: &str,
        method: &str,
        args: &Value,
        timeout: Duration,
    ) -> Result<Value> {
        let target = format!("{implementation}.{method}");
        self.measure(CallKind::Extension, Some(&target), |i| {
            i.call_extension_within(implementation, method, args, timeout)
        })
    }

    fn call_service(
        &self,
        implementation: &str,
        method: &str,
        args: &Value,
        caller: &Value,
        timeout: Duration,
    ) -> Result<Value> {
        let target = format!("{implementation}.{method}");
        self.measure(CallKind::Service, Some(&target), |i| {
            i.call_service(implementation, method, args, caller, timeout)
        })
    }
}

#[cfg(test)]
#[path = "perf_test.rs"]
mod tests;
