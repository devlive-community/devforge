//! Writing down panics.

use std::backtrace::Backtrace;
use std::sync::Arc;

use crate::redact::{redact, redact_frames, redact_location};
use crate::report::{CrashReport, Meta};
use crate::spool::Spool;

/// The kind of crash reports in a spool.
pub const CRASHES: &str = "crash";

/// Records every panic in `spool` (with paths and quoted text removed) before the panic hook
/// that was in place runs. Whether reports are sent is decided later, when they are; the
/// clock gives Unix milliseconds.
pub fn install_panic_hook(spool: Spool, meta: Meta, now: impl Fn() -> u64 + Send + Sync + 'static) {
    let previous = Arc::new(std::panic::take_hook());
    std::panic::set_hook(Box::new(move |info| {
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_default();
        let report = CrashReport {
            schema: 1,
            meta: meta.clone(),
            at_ms: now(),
            thread: std::thread::current()
                .name()
                .unwrap_or("unnamed")
                .to_string(),
            message: redact(&message),
            location: info.location().map_or_else(String::new, |l| {
                format!("{}:{}", redact_location(l.file()), l.line())
            }),
            frames: redact_frames(&Backtrace::force_capture().to_string()),
        };
        if let Ok(body) = serde_json::to_vec(&report) {
            let _ = spool.put(CRASHES, &body, report.at_ms);
            spool.prune(20);
        }
        previous(info);
    }));
}

#[cfg(test)]
#[path = "crash_test.rs"]
mod tests;
