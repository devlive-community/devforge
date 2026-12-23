//! The XML plugin's code. It contributes the extension `xml` (implementation `xml`) to the
//! platform's point `org.devlive.devforge.platform.languageStructure`, whose `analyze`
//! (`{path, version, text, injectors?}`) answers what the editor shows of the file from its syntax tree:
//! token colors, folds, the outline, tag pairs, selection ranges and well-formedness problems
//! (see [`devforge_xml_ide::analyze`]).

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Plugin};
use serde_json::Value;

/// The XML plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct XmlPlugin;

#[derive(Debug, serde::Deserialize)]
struct AnalyzeArgs {
    text: String,
    #[serde(default)]
    injectors: Vec<devforge_xml_ide::Injector>,
}

impl Plugin for XmlPlugin {
    fn call_extension(
        &self,
        _host: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            ("xml", "analyze") => analyze(args),
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }
}

/// `analyze` of the structure point: `{text, injectors?}` (the rest of `{path, version,
/// text}` is not needed) to the structure of that document, with the pieces of other languages
/// the injectors ask for.
pub fn analyze(args: Value) -> Result<Value> {
    let AnalyzeArgs { text, injectors } = serde_json::from_value(args)
        .map_err(|error| Error::new("plugin.params.invalid").with("reason", error.to_string()))?;
    serde_json::to_value(devforge_xml_ide::analyze_with(&text, &injectors))
        .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
