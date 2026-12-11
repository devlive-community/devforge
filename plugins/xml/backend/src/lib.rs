//! The XML plugin's code: basic support for XML files such as Maven's `pom.xml`, without a
//! language service. It contributes the extension `xml` (implementation `xml`) to the
//! platform's point `org.devlive.devforge.platform.languageStructure`, whose `analyze`
//! (`{path, version, text}`) answers the file's folds, outline, tag pairs, selection ranges and
//! well-formedness problems (see [`structure`]). Highlighting comes from a TextMate grammar.

pub mod parse;
pub mod structure;

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, SerialPlugin};
use serde_json::Value;

/// The XML plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct XmlPlugin;

#[derive(Debug, serde::Deserialize)]
struct AnalyzeArgs {
    text: String,
}

impl SerialPlugin for XmlPlugin {
    fn call_extension(
        &mut self,
        _host: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            ("xml", "analyze") => {
                let AnalyzeArgs { text } = serde_json::from_value(args).map_err(|error| {
                    Error::new("plugin.params.invalid").with("reason", error.to_string())
                })?;
                serde_json::to_value(structure::analyze(&text))
                    .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))
            }
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }
}
