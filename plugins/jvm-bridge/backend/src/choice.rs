//! Which Java runtime the plugin runs on, as the user chose in its settings:
//!
//! - `jvm-bridge.runtime` = `ask` (the default): the runtime the plugin downloaded, if any;
//!   otherwise the user is asked about the newest suitable Java on this machine (see
//!   [`crate::local`]), and when there is none the plugin downloads its own.
//! - `local`: a Java on this machine, the one at `jvm-bridge.javaHome`, or the newest one when
//!   that is empty or no longer suitable; when there is none, as `download`.
//! - `download`: the runtime the plugin downloads and keeps itself (see [`crate::runtime`]).

use serde_json::{Map, Value};

use crate::local::LocalJava;
use crate::runtime::Runtime;

/// The setting saying where the runtime comes from.
pub const RUNTIME_KEY: &str = "jvm-bridge.runtime";
/// The setting naming the Java on this machine to run on.
pub const JAVA_HOME_KEY: &str = "jvm-bridge.javaHome";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Ask,
    Local,
    Download,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Local => "local",
            Self::Download => "download",
        }
    }
}

/// What the settings say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub mode: Mode,
    /// Empty when not given.
    pub java_home: String,
}

impl Default for Choice {
    fn default() -> Self {
        Self {
            mode: Mode::Ask,
            java_home: String::new(),
        }
    }
}

impl Choice {
    /// From the settings' values; what is missing or unknown counts as the default.
    pub fn from_settings(values: &Map<String, Value>) -> Self {
        let text = |key: &str| values.get(key).and_then(Value::as_str).unwrap_or_default();
        let mode = match text(RUNTIME_KEY) {
            "local" => Mode::Local,
            "download" => Mode::Download,
            _ => Mode::Ask,
        };
        Self {
            mode,
            java_home: text(JAVA_HOME_KEY).trim().to_string(),
        }
    }
}

/// What to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Run on this runtime.
    Use(Runtime),
    /// Ask the user whether to run on this Java of the machine or download one.
    Ask(LocalJava),
    /// Download the plugin's own runtime.
    Download,
}

/// What `choice` means, with the plugin's own runtime `own` (if downloaded), the Java at the
/// chosen home `chosen` (if suitable) and the suitable ones on this machine `found` (newest
/// first).
pub fn decide(
    choice: &Choice,
    own: Option<Runtime>,
    chosen: Option<LocalJava>,
    found: &[LocalJava],
) -> Decision {
    let own_or_download = |own: Option<Runtime>| own.map_or(Decision::Download, Decision::Use);
    match choice.mode {
        Mode::Local => match chosen.or_else(|| found.first().cloned()) {
            Some(local) => Decision::Use(local.runtime()),
            None => own_or_download(own),
        },
        Mode::Download => own_or_download(own),
        Mode::Ask => match (own, found.first()) {
            (Some(own), _) => Decision::Use(own),
            (None, Some(local)) => Decision::Ask(local.clone()),
            (None, None) => Decision::Download,
        },
    }
}

#[cfg(test)]
#[path = "choice_test.rs"]
mod tests;
