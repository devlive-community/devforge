//! Shadow mode records. With shadow mode on, a capability (completion, hover, definition…)
//! answered by one provider is asked of the next one too, and what both answered is kept as a
//! [`Record`]: one JSON line in a [`Log`] of the user's data folder. A [`Report`] sums the
//! records up by capability and by the kind of difference ([`category`]), the most common first,
//! so the native front end's work goes where it differs most.
//!
//! Records hold no path: the file is named by a fingerprint of its text ([`fingerprint`]).

mod log;
mod record;
mod report;

pub use log::{Log, read_dir};
pub use record::{Record, SAME, category, fingerprint};
pub use report::{CapabilityReport, CategoryCount, Report};
