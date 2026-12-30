//! The Java Code Quality plugin's code: Checkstyle, PMD and SpotBugs on a project's Java code.
//!
//! Check Project asks each tool's build system implementation (its id) `make`: when the tool
//! applies (see [`project::rules`]), the answer runs the plugin's runner
//! (`lib/quality-runner.jar`) with the tool's jars (see [`tools`]) on the JVM Bridge plugin's
//! Java. The runner prints each finding on a line the plugin's console filter reads.
//!
//! The file checker `editor` checks an open file, as saved, on the JVM Bridge plugin's sidecar:
//! by the tools the project has rules for, once their jars are on this machine; it downloads
//! nothing on its own.

pub mod project;
pub mod tools;

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::Duration;

use devforge_base::{Error, Result};
use devforge_process_sdk::{Component, Cx, DownloadRequest, Host, Plugin};
use serde_json::{Value, json};

use crate::project::Choices;
use crate::tools::{TOOLS, Tool};

/// The runner's jar in the package.
pub const RUNNER_JAR: &str = "lib/quality-runner.jar";
/// The runner's class.
const MAIN: &str = "org.devlive.devforge.quality.Main";
/// The JVM Bridge plugin's services: its Java, and the sidecar on it.
const RUNTIME: &str = "devforge:jvm-bridge/runtime@1.0.0";
const SIDECAR: &str = "devforge:jvm-bridge/sidecar@1.0.0";
/// How long the user may take to choose a Java, its download included.
const RUNTIME_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// The longest checking one open file may take, the sidecar's start included.
const FILE_TIMEOUT: Duration = Duration::from_secs(60);

/// The Java Code Quality plugin as the IDE runs it.
#[derive(Debug, Clone, Default)]
pub struct QualityPlugin {
    /// The plugin's package folder.
    dir: Option<PathBuf>,
    /// Its data folder, where downloaded tools stay.
    data: Option<PathBuf>,
    /// The machine's Maven repository.
    maven: Option<PathBuf>,
}

impl QualityPlugin {
    pub fn new() -> Self {
        let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
        let home = var(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
        Self {
            dir: var("DEVFORGE_PLUGIN_DIR"),
            data: var("DEVFORGE_PLUGIN_DATA"),
            maven: home.map(|home| tools::maven_repository(&home)),
        }
    }

    /// The jars of `tool` when all of them are on this machine.
    fn local_jars(&self, tool: &Tool) -> Option<Vec<PathBuf>> {
        tool.libraries
            .iter()
            .map(|library| library.local(self.data.as_deref(), self.maven.as_deref()))
            .collect()
    }

    /// The jars of `tool`, those missing downloaded first, as a task.
    fn jars(&self, host: &Host, tool: &Tool) -> Result<Vec<PathBuf>> {
        if let Some(jars) = self.local_jars(tool) {
            return Ok(jars);
        }
        let key = format!("download-{}", tool.id);
        let task = host.start_task(&key, "task.download", json!({ "tool": tool.title }), true)?;
        // Asked about once: the tool with all it needs.
        let missing: Vec<_> = tool
            .libraries
            .iter()
            .filter(|library| {
                let local = library.local(self.data.as_deref(), self.maven.as_deref());
                local.is_none()
            })
            .collect();
        let component = Component {
            name: tool.title.into(),
            license: Some(tool.license.into()),
            why: Some("download.tool".into()),
            urls: missing.iter().map(|library| library.url()).collect(),
            size: Some(missing.iter().map(|library| library.size).sum()),
            wanted: true,
            ..Component::default()
        };
        let jars = tool
            .libraries
            .iter()
            .map(|library| {
                if let Some(jar) = library.local(self.data.as_deref(), self.maven.as_deref()) {
                    return Ok(jar);
                }
                let done = host.download(&DownloadRequest {
                    url: library.url(),
                    path: library.downloaded(),
                    checksum: Some(json!({ "algorithm": "sha256", "value": library.sha256 })),
                    size: Some(library.size),
                    task: Some(key.clone()),
                    component: Some(component.clone()),
                    ..DownloadRequest::default()
                })?;
                Ok(PathBuf::from(done.path))
            })
            .collect::<Result<Vec<PathBuf>>>();
        match &jars {
            Ok(_) => task.succeed()?,
            Err(error) => task.fail(error)?,
        }
        jars
    }

    fn runner(&self) -> Result<PathBuf> {
        self.dir
            .as_deref()
            .map(|dir| dir.join(RUNNER_JAR))
            .filter(|jar| jar.is_file())
            .ok_or_else(|| Error::new("quality.incomplete"))
    }

    /// How to check the project at `project` with `tool`: no step when it does not apply.
    fn make(&self, host: &Host, tool: &Tool, project: &Path) -> Result<Value> {
        let nothing = json!({ "steps": [] });
        let choices = Choices::of(&host.settings(&Choices::KEYS)?);
        let Some(rules) = project::rules(tool.id, project, &choices) else {
            return Ok(nothing);
        };
        let info = host.request("workspace/get", json!({ "project": project }))?;
        let code = project::code(&info["project"]);
        if code.sources.is_empty() {
            return Ok(nothing);
        }
        let mut classpath = vec![self.runner()?];
        classpath.extend(self.jars(host, tool)?);
        let runtime = host.call_service(
            RUNTIME,
            "get",
            json!({ "project": project }),
            RUNTIME_TIMEOUT,
        )?;
        let java = runtime["java"]
            .as_str()
            .ok_or_else(|| Error::new("quality.incomplete"))?;
        let job = self.write_job(tool, project, &project::job(project, &rules, &code))?;
        Ok(json!({
            "steps": [step(java, &classpath, tool, &job, project)?],
            "compiled": tool.id == "spotbugs",
        }))
    }

    /// Writes what `tool` checks in `project` where the runner reads it.
    fn write_job(&self, tool: &Tool, project: &Path, job: &str) -> Result<PathBuf> {
        let mut hasher = DefaultHasher::new();
        project.hash(&mut hasher);
        let folder = self
            .data
            .as_deref()
            .ok_or_else(|| Error::new("quality.incomplete"))?
            .join("jobs");
        let file = folder.join(format!("{}-{:016x}.txt", tool.id, hasher.finish()));
        std::fs::create_dir_all(&folder)
            .and_then(|()| std::fs::write(&file, job))
            .map_err(|e| {
                Error::new("quality.io")
                    .with("path", file.display().to_string())
                    .with("reason", e.to_string())
            })?;
        Ok(file)
    }

    /// What the tools that check open files find in the file at `path`.
    fn check(&self, host: &Host, project: &Path, path: &Path) -> Result<Value> {
        let choices = Choices::of(&host.settings(&Choices::KEYS)?);
        if !choices.open_files {
            return Ok(Value::Null);
        }
        let mut findings: Vec<Value> = Vec::new();
        for tool in &TOOLS {
            let Some(rules) = project::rules(tool.id, project, &choices)
                .filter(|rules| project::checks_open_files(tool.id, rules))
            else {
                continue;
            };
            let Some(jars) = self.local_jars(tool) else {
                continue;
            };
            let call = json!({
                "purpose": "check",
                "classpath": [RUNNER_JAR],
                "method": "java-quality/check",
                "params": {
                    "jars": jars,
                    "tool": [tool.id],
                    "project": [project],
                    "rules": [rules],
                    "source": [path],
                },
                "project": project,
                "timeoutMs": u64::try_from(FILE_TIMEOUT.as_millis()).unwrap_or(u64::MAX),
            });
            let answer = host.call_service(SIDECAR, "call", call, FILE_TIMEOUT)?;
            let source = tool.title.split(' ').next().unwrap_or_default();
            for mut finding in answer["findings"].as_array().cloned().unwrap_or_default() {
                finding["source"] = json!(source);
                findings.push(finding);
            }
        }
        Ok(json!({ "findings": findings }))
    }
}

/// The command that has the runner check `job` with `tool`.
pub fn step(
    java: &str,
    classpath: &[PathBuf],
    tool: &Tool,
    job: &Path,
    project: &Path,
) -> Result<Value> {
    let classpath = std::env::join_paths(classpath)
        .map_err(|e| Error::new("quality.classpath").with("reason", e.to_string()))?;
    Ok(json!({
        "command": java,
        "args": [
            "-Dfile.encoding=UTF-8",
            "-Dstdout.encoding=UTF-8",
            "-Dstderr.encoding=UTF-8",
            "-Djava.awt.headless=true",
            "-Dslf4j.internal.verbosity=ERROR",
            "-cp",
            classpath.to_string_lossy(),
            MAIN,
            tool.id,
            tool.title,
            job,
        ],
        "cwd": project,
    }))
}

impl Plugin for QualityPlugin {
    fn call_extension(
        &self,
        cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        let path = |key: &str| PathBuf::from(args[key].as_str().unwrap_or_default());
        match (tools::tool(implementation), implementation, method) {
            (Some(tool), _, "make") => self.make(cx.host(), tool, &path("project")),
            (None, "editor", "check") => self.check(cx.host(), &path("project"), &path("path")),
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
