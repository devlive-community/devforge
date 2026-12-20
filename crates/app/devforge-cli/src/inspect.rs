//! `devforge-cli inspect <project>`: the problems of a project folder as the IDE's inspections
//! find them, for continuous integration: as text, JSON or SARIF 2.1.0, and an exit code that
//! fails the build at the severity asked for.
//!
//! Each installed plugin contributing to [`INSPECTOR_POINT`] inspects the files it knows:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.inspector"]]
//! id = "java"
//! extensions = [".java"]
//! impl = "inspector"
//! ```
//!
//! Its process is started and its `inspect` called with `{project, jdk?, classpath,
//! sourceRoots, paths}` (absolute paths; `paths` empty for everything). It answers
//! `{problems: [{path, start, end, severity, key, params}]}`, offsets in bytes of the file and
//! `key` a message of its own (`locales/en.json`), which the report writes out.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use devforge_base::{Error, Result};
use devforge_plugin_manager::{InstalledPlugin, PluginDirs, scan_installed};
use devforge_process_host::{LaunchSpec, NoHost, ProcessPlugin};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The point of plugins that inspect a project's files.
pub const INSPECTOR_POINT: &str = "org.devlive.devforge.platform.inspector";
/// The longest one inspection may take.
const INSPECT_TIMEOUT: Duration = Duration::from_secs(60 * 60);

/// What to inspect, and with what.
#[derive(Debug, Clone, Default)]
pub struct Options {
    pub project: PathBuf,
    pub jdk: Option<PathBuf>,
    pub classpath: Vec<PathBuf>,
    pub source_roots: Vec<PathBuf>,
    /// The files or folders to report on; empty for the whole project.
    pub paths: Vec<PathBuf>,
}

/// A plugin that inspects, and the implementation that does.
#[derive(Debug, Clone)]
pub struct Inspector<'a> {
    pub plugin: &'a InstalledPlugin,
    pub implementation: String,
}

#[derive(Debug, Deserialize)]
struct InspectorPayload {
    #[serde(rename = "impl")]
    implementation: String,
}

#[derive(Debug, Deserialize)]
struct Answer {
    problems: Vec<RawProblem>,
}

#[derive(Debug, Deserialize)]
struct RawProblem {
    path: PathBuf,
    start: usize,
    end: usize,
    severity: String,
    key: String,
    #[serde(default)]
    params: BTreeMap<String, Value>,
}

/// One problem, as reported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    /// Relative to the project, with `/`.
    pub path: String,
    /// From 1; columns count characters.
    pub line: usize,
    pub column: usize,
    pub end_line: usize,
    pub end_column: usize,
    /// `error`, `warning` or another the plugin gives (taken as a note).
    pub severity: String,
    /// The rule: the plugin's message key.
    pub rule: String,
    pub message: String,
    /// The plugin that found it.
    pub plugin: String,
}

/// Everything found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Report {
    pub problems: Vec<Problem>,
    pub errors: usize,
    pub warnings: usize,
}

/// When the command fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailOn {
    Error,
    Warning,
    Never,
}

impl Report {
    /// Whether the report fails the build at `fail_on`.
    pub fn fails(&self, fail_on: FailOn) -> bool {
        match fail_on {
            FailOn::Error => self.errors > 0,
            FailOn::Warning => self.errors + self.warnings > 0,
            FailOn::Never => false,
        }
    }

    /// `path:line:column: severity: message [rule]` per problem, then a count.
    pub fn render_text(&self) -> String {
        let mut out = String::new();
        for p in &self.problems {
            out.push_str(&format!(
                "{}:{}:{}: {}: {} [{}]\n",
                p.path, p.line, p.column, p.severity, p.message, p.rule
            ));
        }
        out.push_str(&format!(
            "{} {}, {} {}",
            self.errors,
            if self.errors == 1 { "error" } else { "errors" },
            self.warnings,
            if self.warnings == 1 {
                "warning"
            } else {
                "warnings"
            }
        ));
        out
    }

    /// The report as a SARIF 2.1.0 log, one run, each rule once.
    pub fn to_sarif(&self) -> Value {
        let mut rules: Vec<&str> = self.problems.iter().map(|p| p.rule.as_str()).collect();
        rules.sort_unstable();
        rules.dedup();
        let results: Vec<Value> = self
            .problems
            .iter()
            .map(|p| {
                let level = match p.severity.as_str() {
                    "error" => "error",
                    "warning" => "warning",
                    _ => "note",
                };
                json!({
                    "ruleId": p.rule,
                    "level": level,
                    "message": { "text": p.message },
                    "locations": [{ "physicalLocation": {
                        "artifactLocation": { "uri": p.path, "uriBaseId": "%SRCROOT%" },
                        "region": {
                            "startLine": p.line,
                            "startColumn": p.column,
                            "endLine": p.end_line,
                            "endColumn": p.end_column,
                        },
                    } }],
                })
            })
            .collect();
        json!({
            "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
            "version": "2.1.0",
            "runs": [{
                "tool": { "driver": {
                    "name": "DevForge",
                    "version": env!("CARGO_PKG_VERSION"),
                    "rules": rules.iter().map(|id| json!({ "id": id })).collect::<Vec<_>>(),
                } },
                "results": results,
            }],
        })
    }
}

/// The plugins of `plugins` that inspect.
pub fn inspectors(plugins: &[InstalledPlugin]) -> Vec<Inspector<'_>> {
    let mut found = Vec::new();
    for plugin in plugins {
        for payload in plugin
            .manifest
            .extensions
            .get(INSPECTOR_POINT)
            .into_iter()
            .flatten()
        {
            if let Ok(payload) = serde_json::from_value::<InspectorPayload>(payload.clone()) {
                found.push(Inspector {
                    plugin,
                    implementation: payload.implementation,
                });
            }
        }
    }
    found
}

/// The arguments of `inspect`, paths made absolute.
pub fn inspect_args(options: &Options) -> Result<Value> {
    let absolute = |path: &Path| std::path::absolute(path).map_err(|e| io_error(path, &e));
    let all = |paths: &[PathBuf]| {
        paths
            .iter()
            .map(|p| absolute(p))
            .collect::<Result<Vec<_>>>()
    };
    Ok(json!({
        "project": absolute(&options.project)?,
        "jdk": options.jdk.as_deref().map(absolute).transpose()?,
        "classpath": all(&options.classpath)?,
        "sourceRoots": all(&options.source_roots)?,
        "paths": all(&options.paths)?,
    }))
}

/// Inspects the project with the plugins installed in `roots`; `call` runs an inspector's
/// `inspect` (see [`call_plugin`]). `cli.inspect.no-inspector` when no plugin inspects.
pub fn inspect(
    roots: &[PathBuf],
    options: &Options,
    call: &dyn Fn(&Inspector<'_>, &Value) -> Result<Value>,
) -> Result<Report> {
    if !options.project.is_dir() {
        return Err(Error::new("cli.inspect.not-a-folder")
            .with("path", options.project.display().to_string()));
    }
    let mut plugins = Vec::new();
    for root in roots {
        // Absolute, so that the plugins' programs start from anywhere.
        let root = std::path::absolute(root).map_err(|e| io_error(root, &e))?;
        plugins.extend(scan_installed(&PluginDirs::new(root))?.plugins);
    }
    let inspectors = inspectors(&plugins);
    if inspectors.is_empty() {
        return Err(Error::new("cli.inspect.no-inspector"));
    }
    let args = inspect_args(options)?;
    let project =
        std::path::absolute(&options.project).map_err(|e| io_error(&options.project, &e))?;
    let mut report = Report::default();
    for inspector in &inspectors {
        let answer: Answer = serde_json::from_value(call(inspector, &args)?).map_err(|e| {
            Error::new("cli.inspect.answer-invalid")
                .with("plugin", inspector.plugin.manifest.plugin.id.as_str())
                .with("reason", e.to_string())
        })?;
        let messages = messages(&inspector.plugin.location);
        let mut texts: BTreeMap<PathBuf, Option<String>> = BTreeMap::new();
        for raw in answer.problems {
            let text = texts
                .entry(raw.path.clone())
                .or_insert_with(|| std::fs::read_to_string(&raw.path).ok());
            let (line, column) = position(text.as_deref(), raw.start);
            let (end_line, end_column) = position(text.as_deref(), raw.end);
            let path = raw
                .path
                .strip_prefix(&project)
                .unwrap_or(&raw.path)
                .to_string_lossy()
                .replace('\\', "/");
            match raw.severity.as_str() {
                "error" => report.errors += 1,
                "warning" => report.warnings += 1,
                _ => {}
            }
            report.problems.push(Problem {
                path,
                line,
                column,
                end_line,
                end_column,
                message: message(&messages, &raw.key, &raw.params),
                severity: raw.severity,
                rule: raw.key,
                plugin: inspector.plugin.manifest.plugin.id.as_str().to_string(),
            });
        }
    }
    report
        .problems
        .sort_by(|a, b| (&a.path, a.line, a.column).cmp(&(&b.path, b.line, b.column)));
    Ok(report)
}

/// The line and column (from 1, in characters) of byte `offset` of `text`.
fn position(text: Option<&str>, offset: usize) -> (usize, usize) {
    let Some(text) = text else {
        return (1, 1);
    };
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    let before = &text[..offset];
    let line = before.matches('\n').count() + 1;
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    (line, before[line_start..].chars().count() + 1)
}

/// The English messages of the plugin at `location`.
fn messages(location: &Path) -> BTreeMap<String, String> {
    std::fs::read_to_string(location.join("locales").join("en.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// The message `key` with its `{name}` parameters filled in; the key when there is none.
fn message(
    messages: &BTreeMap<String, String>,
    key: &str,
    params: &BTreeMap<String, Value>,
) -> String {
    let Some(text) = messages.get(key) else {
        return key.to_string();
    };
    params.iter().fold(text.clone(), |text, (name, value)| {
        let value = value
            .as_str()
            .map_or_else(|| value.to_string(), str::to_string);
        text.replace(&format!("{{{name}}}"), &value)
    })
}

/// Starts the inspector's process, calls its `inspect` with `args` and stops it.
pub fn call_plugin(inspector: &Inspector<'_>, args: &Value) -> Result<Value> {
    let spec = LaunchSpec::from_manifest(&inspector.plugin.manifest, &inspector.plugin.location)?;
    let process = ProcessPlugin::launch(&spec, Arc::new(NoHost))?;
    process.activate()?;
    let answer =
        process.call_extension_within(&inspector.implementation, "inspect", args, INSPECT_TIMEOUT);
    process.shutdown();
    answer
}

fn io_error(path: &Path, error: &std::io::Error) -> Error {
    Error::new("cli.io")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

#[cfg(test)]
#[path = "inspect_test.rs"]
mod tests;
