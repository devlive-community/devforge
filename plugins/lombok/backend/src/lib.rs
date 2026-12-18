//! The Lombok plugin: its extension `lombok` (implementation `lombok`) of the Java plugin's
//! point `org.devlive.devforge.java.augmentProvider` answers `augment` with the members
//! Lombok's annotations give each class of a file (see [`members`]), reading the
//! `lombok.config` files above it (see [`config`]).

pub mod config;
pub mod members;

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Plugin};
use serde_json::{Value, json};

use crate::config::Config;
use crate::members::Request;

/// The method the Java plugin calls.
pub const AUGMENT: &str = "augment";

/// The answer to `augment` for `request`: `{types: [{name, members}]}`.
pub fn augment(args: Value) -> Result<Value> {
    let request: Request = serde_json::from_value(args)
        .map_err(|e| Error::new("lombok.bad-request").with("reason", e.to_string()))?;
    let config = Config::for_file(&request.path);
    let types: Vec<Value> = members::members(&request, &config)
        .into_iter()
        .map(|(name, members)| json!({ "name": name, "members": members }))
        .collect();
    Ok(json!({ "types": types }))
}

/// The plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct LombokPlugin;

impl Plugin for LombokPlugin {
    fn call_extension(
        &self,
        _cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            ("lombok", AUGMENT) => augment(args),
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
