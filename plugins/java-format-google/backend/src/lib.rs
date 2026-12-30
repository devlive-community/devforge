//! The Google Java Format plugin's code: the formatter `google`, which formats Java files with
//! google-java-format on the JVM Bridge plugin's sidecar (`jvm/google-format-bridge`) once the
//! setting `style` names a style, and leaves them to the other formatters until then.

use std::path::{Path, PathBuf};
use std::time::Duration;

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Plugin};
use serde_json::{Map, Value, json};

/// The JVM Bridge plugin's service.
pub const INTERFACE: &str = "devforge:jvm-bridge/sidecar@1.0.0";
/// The longest formatting one file may take, the sidecar's start included.
pub const TIMEOUT: Duration = Duration::from_secs(60);
/// The settings, as the IDE keeps them.
pub const STYLE_KEY: &str = "java-format-google.style";
pub const FIX_IMPORTS_KEY: &str = "java-format-google.fixImports";
/// The packages of the JDK's compiler google-java-format parses Java with.
const EXPORTS: [&str; 6] = ["api", "code", "file", "parser", "tree", "util"];

/// The Google Java Format plugin as the IDE runs it.
#[derive(Debug, Default, Clone, Copy)]
pub struct GoogleFormatPlugin;

/// What the sidecar is asked to format `text`, `None` while no style is chosen.
pub fn request(settings: &Map<String, Value>, text: &str) -> Option<Value> {
    let style = settings.get(STYLE_KEY).and_then(Value::as_str)?;
    if !matches!(style, "google" | "aosp") {
        return None;
    }
    let fix_imports = settings
        .get(FIX_IMPORTS_KEY)
        .and_then(Value::as_bool)
        .unwrap_or(true);
    Some(json!({ "text": text, "style": style, "fixImports": fix_imports }))
}

/// The formatter's answer for the sidecar's.
pub fn answer(formatted: &Value) -> Result<Value> {
    if formatted["broken"] == json!(true) {
        return Ok(json!({ "reason": "format.syntax-errors" }));
    }
    match formatted["text"].as_str() {
        Some(text) => Ok(json!({ "text": text })),
        None => Err(Error::new("plugin.result.invalid").with("reason", "no text from the sidecar")),
    }
}

/// The compiler's packages as the sidecar's `exports`.
pub fn exports() -> Vec<String> {
    EXPORTS
        .iter()
        .map(|package| format!("jdk.compiler/com.sun.tools.javac.{package}"))
        .collect()
}

/// The jars of the plugin's package, relative to it, for the sidecar's class path.
pub fn classpath(plugin_dir: &Path) -> Vec<String> {
    let mut jars: Vec<String> = std::fs::read_dir(plugin_dir.join("lib"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".jar"))
        .map(|name| format!("lib/{name}"))
        .collect();
    jars.sort();
    jars
}

impl Plugin for GoogleFormatPlugin {
    fn call_extension(
        &self,
        cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        if (implementation, method) != ("google", "format") {
            return Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method));
        }
        let host = cx.host();
        let settings = host.settings(&[STYLE_KEY, FIX_IMPORTS_KEY])?;
        let Some(params) = request(&settings, args["text"].as_str().unwrap_or_default()) else {
            return Ok(json!({ "pass": true }));
        };
        let dir = std::env::var_os("DEVFORGE_PLUGIN_DIR")
            .map(PathBuf::from)
            .ok_or_else(|| Error::new("format.incomplete"))?;
        let call = json!({
            "purpose": "format",
            "classpath": classpath(&dir),
            "exports": exports(),
            "method": "google-format/format",
            "params": params,
            "project": args["path"],
            "timeoutMs": u64::try_from(TIMEOUT.as_millis()).unwrap_or(u64::MAX),
        });
        answer(&host.call_service(INTERFACE, "call", call, TIMEOUT)?)
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
