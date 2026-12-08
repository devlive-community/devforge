//! The JVM plugin's code. For now: the JDK provider of the toolchains plugin, which finds the
//! JDKs installed on this machine (see [`detect`]).
//!
//! It contributes the extension `jdk` (implementation `jdk`) to the toolchains plugin's point
//! `org.devlive.devforge.toolchains.provider`; the toolchains plugin calls its `detect` method,
//! answered with `{toolchains: [..]}` in the toolchains plugin's shape.

pub mod detect;
pub mod release;

use devforge_base::{Error, Result};
use devforge_process_sdk::{Host, Plugin};
use serde_json::{Value, json};

use crate::detect::{Places, detect};

/// The JVM plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct JvmPlugin {
    /// Where to look; this machine's unless a test says otherwise.
    places: Option<Places>,
}

impl JvmPlugin {
    pub fn new() -> Self {
        Self::default()
    }

    /// The plugin looking for JDKs in `places`.
    pub fn with_places(places: Places) -> Self {
        Self {
            places: Some(places),
        }
    }
}

impl Plugin for JvmPlugin {
    fn call_extension(
        &mut self,
        _host: &Host,
        implementation: &str,
        method: &str,
        _args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            ("jdk", "detect") => {
                let places = self.places.clone().unwrap_or_else(Places::current);
                Ok(json!({ "toolchains": detect(&places) }))
            }
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
