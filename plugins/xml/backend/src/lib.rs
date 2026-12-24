//! The XML plugin's code. It contributes the extension `xml` (implementation `xml`) to the
//! platform's point `org.devlive.devforge.platform.languageStructure`, whose `analyze`
//! (`{path, version, text, injectors?}`) answers what the editor shows of the file from its syntax tree:
//! token colors, folds, the outline, tag pairs, selection ranges and well-formedness problems
//! (see [`devforge_xml_ide::analyze`]).

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Plugin};
use serde_json::{Map, Value, json};

/// The setting of how far a level is indented.
const INDENT_SIZE: &str = "xml.indentSize";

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
        cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            ("xml", "analyze") => analyze(args),
            ("xml", "format") => format(args, indent(&cx.settings(&[INDENT_SIZE])?)),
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

/// `format` of the platform's formatter point: `{text}` (the rest of `{path, version, text}`
/// is not needed) to `{text}`, or to `{reason}` when the file is left as it is.
pub fn format(args: Value, indent: usize) -> Result<Value> {
    let AnalyzeArgs { text, .. } = serde_json::from_value(args)
        .map_err(|error| Error::new("plugin.params.invalid").with("reason", error.to_string()))?;
    Ok(match devforge_xml_ide::format::format(&text, indent) {
        Ok(text) => json!({ "text": text }),
        Err(declined) => json!({ "reason": declined.key() }),
    })
}

/// The spaces of a level, from the plugin's settings.
fn indent(values: &Map<String, Value>) -> usize {
    values
        .get(INDENT_SIZE)
        .and_then(Value::as_u64)
        .and_then(|value| usize::try_from(value.clamp(1, 16)).ok())
        .unwrap_or(4)
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
