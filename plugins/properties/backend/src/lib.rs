//! The Properties plugin's code. It contributes the extension `properties` (implementation
//! `properties`) to the platform's point `org.devlive.devforge.platform.languageStructure`,
//! whose `analyze` (`{path, version, text}`) answers what the editor shows of the file from
//! its syntax tree (see [`devforge_properties_ide::analyze`]).

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Plugin};
use serde_json::Value;

/// The Properties plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct PropertiesPlugin;

#[derive(Debug, serde::Deserialize)]
struct AnalyzeArgs {
    text: String,
}

impl Plugin for PropertiesPlugin {
    fn call_extension(
        &self,
        _host: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            ("properties", "analyze") => analyze(args),
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }
}

/// `analyze` of the structure point: `{text}` (the rest of `{path, version, text}` is not
/// needed) to the structure of that file.
pub fn analyze(args: Value) -> Result<Value> {
    let AnalyzeArgs { text } = serde_json::from_value(args)
        .map_err(|error| Error::new("plugin.params.invalid").with("reason", error.to_string()))?;
    serde_json::to_value(devforge_properties_ide::analyze(&text))
        .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
