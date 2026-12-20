//! Telemetry: anonymous usage statistics and crash reports, both off until the user agrees.
//!
//! What is collected is listed here and nowhere else:
//! - usage ([`UsageReport`]): how often named features were used (counters) and how long named
//!   operations took (histograms in fixed buckets), per day, with the product version, operating
//!   system, architecture and interface language;
//! - crashes ([`CrashReport`]): the panic message and frames with paths and quoted text
//!   removed ([`redact`]), the thread name and the same product facts.
//!
//! Never: code, file names or paths, project names, account names. Reports carry a random
//! installation id ([`installation_id`]) that is replaced whenever the user turns sharing off.
//! Reports wait in a [`Spool`] and are sent by [`send_pending`] through an [`Upload`].

mod crash;
mod recorder;
mod redact;
mod report;
mod spool;

pub use crash::{CRASHES, install_panic_hook};
pub use recorder::{BUCKETS_MS, Recorded, Recorder, valid_name};
pub use redact::{redact, redact_frames, redact_location};
pub use report::{CrashReport, Meta, UsageReport, installation_id};
pub use spool::{Spool, Upload, send_pending};
