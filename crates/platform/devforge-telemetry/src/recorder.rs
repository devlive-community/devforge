//! Counting feature use and timing operations, in memory until a report is taken.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// Upper bounds (milliseconds) of the histogram buckets; one more bucket holds the rest.
pub const BUCKETS_MS: [u64; 9] = [10, 50, 100, 250, 500, 1_000, 2_500, 5_000, 10_000];

/// Whether `name` may be recorded: lowercase ASCII letters, digits, `.`, `-` and `_`, at most
/// 96 long, so nothing a user typed (paths, text) can become a metric.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 96
        && name.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'_')
        })
        && name.as_bytes()[0].is_ascii_alphanumeric()
}

/// Counters and histograms by name.
pub type Recorded = (BTreeMap<String, u64>, BTreeMap<String, Vec<u64>>);

#[derive(Default)]
struct Data {
    counters: BTreeMap<String, u64>,
    histograms: BTreeMap<String, Vec<u64>>,
}

/// What has been recorded since the last [`take`](Recorder::take); records nothing while off.
#[derive(Default)]
pub struct Recorder {
    enabled: AtomicBool,
    data: Mutex<Data>,
}

impl std::fmt::Debug for Recorder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Recorder")
            .field("enabled", &self.enabled())
            .finish_non_exhaustive()
    }
}

impl Recorder {
    fn data(&self) -> std::sync::MutexGuard<'_, Data> {
        self.data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    /// Turning it off forgets what was recorded.
    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
        if !enabled {
            *self.data() = Data::default();
        }
    }

    /// Counts one use of `name`.
    pub fn count(&self, name: &str) {
        if self.enabled() && valid_name(name) {
            *self.data().counters.entry(name.to_string()).or_default() += 1;
        }
    }

    /// Records that `name` took `ms` milliseconds.
    pub fn time(&self, name: &str, ms: u64) {
        if self.enabled() && valid_name(name) {
            let bucket = BUCKETS_MS
                .iter()
                .position(|bound| ms <= *bound)
                .unwrap_or(BUCKETS_MS.len());
            let mut data = self.data();
            let counts = data
                .histograms
                .entry(name.to_string())
                .or_insert_with(|| vec![0; BUCKETS_MS.len() + 1]);
            counts[bucket] += 1;
        }
    }

    /// What was recorded, without forgetting it.
    pub fn peek(&self) -> Recorded {
        let data = self.data();
        (data.counters.clone(), data.histograms.clone())
    }

    /// What was recorded, forgetting it; `None` if nothing was.
    pub fn take(&self) -> Option<Recorded> {
        let data = std::mem::take(&mut *self.data());
        (!data.counters.is_empty() || !data.histograms.is_empty())
            .then_some((data.counters, data.histograms))
    }
}

#[cfg(test)]
#[path = "recorder_test.rs"]
mod tests;
