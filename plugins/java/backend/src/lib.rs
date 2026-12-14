//! The Java plugin's code. It contributes the extension `java` (implementation `java`) to the
//! platform's point `org.devlive.devforge.platform.languageStructure`, whose `analyze`
//! (`{path, version, text}`) answers what the editor shows of the file from its syntax tree
//! (see [`devforge_java_ide::analyze`]).
//!
//! It also contributes `java` to `org.devlive.devforge.platform.formatter`, whose `format`
//! (`{path, version, text}`) answers the text laid out by the code style the user set in the
//! plugin's settings (`{text}`), or why it was not formatted (`{reason}`, a message key).
//!
//! Its implementation `stubs` of `org.devlive.devforge.platform.stubIndex` answers `index`
//! (`{path, text}`) with the keys of the Java stub indexes in the file (see
//! [`devforge_java_stubs::stub_keys`]).
//!
//! Its language service `java` (`org.devlive.devforge.platform.languageService`) answers
//! `definition`, `implementation` and `typeDefinition` from a model of each open project (see
//! [`navigation`]).
//!
//! When a project opens, it mounts the shared index of the JDK in it, building it first when
//! the IDE has none (see [`jdk_index`]). Its contribution `jdk` to
//! `org.devlive.devforge.platform.sharedIndex` builds that bundle for `devforge-cli index
//! build` with `buildShared` (`{kind, input, dir, versions}`).

pub mod jdk_index;
pub mod navigation;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use devforge_base::{Error, Result};
use devforge_java_format::JavaStyle;
use devforge_process_sdk::{Cx, Host, Plugin};
use serde_json::{Map, Value, json};

use navigation::Asked;

/// The settings of the code style, as the IDE keeps them.
const STYLE_KEYS: [&str; 5] = [
    "java.indentSize",
    "java.continuationIndentSize",
    "java.useTabs",
    "java.lineWidth",
    "java.keepBlankLines",
];

/// What the IDE says when a project's model changes: `{project}`.
pub const WORKSPACE_CHANGED: &str = "platform.workspace.changed";

/// The Java plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct JavaPlugin {
    navigation: Arc<navigation::Navigation>,
}

/// A project's model and JDK, from the IDE.
#[derive(Clone)]
struct HostSources(Host);

impl navigation::Sources for HostSources {
    fn workspace(&self, root: &Path) -> Result<Value> {
        self.0.request("workspace/get", json!({ "project": root }))
    }

    fn jdk(&self, _root: &Path) -> Option<PathBuf> {
        jdk_index::jdk_home()
    }
}

#[derive(Debug, serde::Deserialize)]
struct AnalyzeArgs {
    text: String,
}

#[derive(Debug, serde::Deserialize)]
struct IndexArgs {
    path: String,
    text: String,
}

impl Plugin for JavaPlugin {
    fn event(&self, cx: &Cx, topic: &str, event: Value) {
        if topic == devforge_process_sdk::PROJECT_OPENED {
            if let Some(project) = event["project"].as_str() {
                self.navigation.opened(
                    PathBuf::from(project),
                    Arc::new(HostSources(cx.host().clone())),
                );
            }
            jdk_index::project_opened(cx.host(), event);
        } else if topic == WORKSPACE_CHANGED
            && let Some(project) = event["project"].as_str()
        {
            self.navigation.changed(Path::new(project));
        }
    }

    fn call_extension(
        &self,
        host: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            ("java", "analyze") => analyze(args),
            ("java", "definition" | "implementation" | "typeDefinition") => {
                let asked = match method {
                    "definition" => Asked::Declaration,
                    "implementation" => Asked::Implementations,
                    _ => Asked::TypeDeclaration,
                };
                self.navigation
                    .places(asked, args, &HostSources(host.host().clone()))
            }
            ("java", "format") => format(args, &style(&host.settings(&STYLE_KEYS)?)),
            ("stubs", "index") => index(args),
            ("stubs", "buildShared") => jdk_index::build_shared(args),
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }
}

/// `analyze` of the structure point: `{text}` (the rest of `{path, version, text}` is not
/// needed) to the structure of that Java source.
pub fn analyze(args: Value) -> Result<Value> {
    let AnalyzeArgs { text } = text_of(args)?;
    serde_json::to_value(devforge_java_ide::analyze(&text))
        .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))
}

/// `format` of the formatter point: `{text}` laid out by `style`, as `{text}`, or `{reason}`.
pub fn format(args: Value, style: &JavaStyle) -> Result<Value> {
    let AnalyzeArgs { text } = text_of(args)?;
    Ok(match devforge_java_format::format(&text, style) {
        Ok(text) => json!({ "text": text }),
        Err(declined) => json!({ "reason": declined.key() }),
    })
}

/// `index` of the stub index point: `{path, text}` to the keys of each Java stub index, with
/// the offsets of the declarations they find. The file's name names the class a file of bare
/// methods declares.
pub fn index(args: Value) -> Result<Value> {
    let IndexArgs { path, text } = serde_json::from_value(args)
        .map_err(|error| Error::new("plugin.params.invalid").with("reason", error.to_string()))?;
    let stem = std::path::Path::new(&path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let stub = devforge_java_stubs::parse_stub(&text, stem);
    serde_json::to_value(devforge_java_stubs::stub_keys(&stub))
        .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))
}

/// The code style the settings say, each value kept within its bounds; one missing or of the
/// wrong type is its default.
pub fn style(values: &Map<String, Value>) -> JavaStyle {
    let default = JavaStyle::default();
    let number = |key: &str, min: u64, max: u64, fallback: u64| {
        values
            .get(key)
            .and_then(Value::as_u64)
            .map_or(fallback, |value| value.clamp(min, max))
    };
    let small = |key: &str, min: u8, max: u8, fallback: u8| {
        u8::try_from(number(key, min.into(), max.into(), fallback.into())).unwrap_or(fallback)
    };
    JavaStyle {
        indent: small("java.indentSize", 1, 16, default.indent),
        continuation_indent: small(
            "java.continuationIndentSize",
            0,
            32,
            default.continuation_indent,
        ),
        use_tabs: values
            .get("java.useTabs")
            .and_then(Value::as_bool)
            .unwrap_or(default.use_tabs),
        line_width: u32::try_from(number("java.lineWidth", 40, 400, default.line_width.into()))
            .unwrap_or(default.line_width),
        keep_blank_lines: small("java.keepBlankLines", 0, 10, default.keep_blank_lines),
    }
}

fn text_of(args: Value) -> Result<AnalyzeArgs> {
    serde_json::from_value(args)
        .map_err(|error| Error::new("plugin.params.invalid").with("reason", error.to_string()))
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
