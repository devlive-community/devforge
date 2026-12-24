//! Java run configurations: a main class of the project (`application`) and a JAR file
//! (`jar`), the types this plugin contributes to the platform's
//! `org.devlive.devforge.platform.runConfigurationType` point (implementation `run`).
//!
//! The platform asks `launch` with `{project, configuration: {name, type, options}}`; the
//! answer is the `java` command of the chosen JDK with its arguments.
//!
//! A main class runs on its module's classpath, read from the project model: the module's class
//! output folder (the `java` property `output`, which the importer records), those of its Kotlin
//! classes and its resources where the build tool keeps them apart (`kotlinOutput`,
//! `resourceOutput`), the output of the modules it depends on, and the libraries they use; test and provided dependencies are left
//! out. The classes must have been built: an output folder that is not there is an error.
//!
//! The JDK is the one the configuration names (`jdk`, a JDK folder), else one of the JDKs on
//! this machine (see [`crate::detect`]) that meets what the project asks for (see
//! [`crate::requirements`]) or, failing that, the module's language level; with no requirement
//! the one `JAVA_HOME` names, else the newest.
//!
//! The types are debugged by a `java` debugger (any plugin's debug adapter of that type): asked
//! `debug`, the plugin answers the same command with the JVM waiting for a debugger on a free
//! local port (JDWP), and the debugger attaches to it once the JVM says it listens.
//!
//! A `remote` configuration (`{host, port}`) is a JVM that runs already: only `debug` is asked,
//! and the debugger attaches there.

use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::detect::{FoundJdk, describe};
use crate::requirements::{Requirement, major};

/// The implementation the run configuration types name.
pub const IMPLEMENTATION: &str = "run";
/// A classpath longer than this goes in `CLASSPATH`, out of the command line's way.
pub const LONG_CLASSPATH: usize = 8_000;

/// The debugger type that debugs the types.
pub const DEBUGGER: &str = "java";
/// What a JVM writes once it waits for a debugger.
pub const DEBUG_READY: &str = "Listening for transport dt_socket at address:";
/// How long the debugger may take to attach, in milliseconds.
const ATTACH_TIMEOUT_MS: u64 = 30_000;

/// A configuration's options, of either type.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Options {
    pub main_class: String,
    pub module: String,
    pub jar_path: String,
    pub program_arguments: Vec<String>,
    pub vm_options: Vec<String>,
    pub working_directory: String,
    pub environment: Vec<String>,
    pub jdk: String,
}

/// The path of a model path (`file:///…`).
pub fn local(path: &str) -> Option<PathBuf> {
    let rest = path.strip_prefix("file://")?;
    let bytes = rest.as_bytes();
    // `file:///C:/x` on Windows.
    if cfg!(windows) && bytes.len() > 2 && bytes[0] == b'/' && bytes[2] == b':' {
        return Some(PathBuf::from(&rest[1..]));
    }
    Some(PathBuf::from(rest))
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// The java module of `model` (`workspace/get`'s `project`) whose main sources hold
/// `main_class`; `named` when the configuration names one.
pub fn module_of(model: &Value, main_class: &str, named: &str) -> Result<String> {
    let modules = model["modules"].as_object();
    if !named.trim().is_empty() {
        return match modules.and_then(|m| m.get(named.trim())) {
            Some(_) => Ok(named.trim().to_string()),
            None => Err(Error::new("run.module-unknown").with("module", named.trim())),
        };
    }
    let relative = format!("{}.java", main_class.replace('.', "/"));
    let kotlin = format!("{}.kt", main_class.trim_end_matches("Kt").replace('.', "/"));
    for (name, module) in modules.into_iter().flatten() {
        if module["kind"] != "java" {
            continue;
        }
        for content in module["contentRoots"].as_array().into_iter().flatten() {
            for root in content["sourceRoots"].as_array().into_iter().flatten() {
                if root["kind"] != "main" {
                    continue;
                }
                let Some(dir) = root["path"].as_str().and_then(local) else {
                    continue;
                };
                if dir.join(&relative).is_file() || dir.join(&kotlin).is_file() {
                    return Ok(name.clone());
                }
            }
        }
    }
    Err(Error::new("run.class-not-found").with("class", main_class))
}

/// Whether a dependency of `scope` is on the classpath a program runs with.
fn runs_with(scope: &str) -> bool {
    !matches!(scope, "test" | "provided")
}

/// What `module` of `model` runs on: its classes, then what it depends on, nearest first.
/// Errors when a module's classes were never built or the importer did not say where they go.
pub fn classpath(model: &Value, module: &str) -> Result<Vec<PathBuf>> {
    let mut entries: Vec<PathBuf> = Vec::new();
    let mut add = |path: PathBuf| {
        if !entries.contains(&path) {
            entries.push(path);
        }
    };
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut queue = VecDeque::from([module.to_string()]);
    while let Some(name) = queue.pop_front() {
        if !seen.insert(name.clone()) {
            continue;
        }
        let entity = &model["modules"][&name];
        if entity.is_null() {
            return Err(Error::new("run.module-unknown").with("module", name));
        }
        if entity["kind"] == "java" {
            let java = &entity["properties"]["java"];
            let folder = |key: &str| java[key].as_str().and_then(local);
            let output = folder("output")
                .ok_or_else(|| Error::new("run.output-unknown").with("module", name.clone()))?;
            let kotlin = folder("kotlinOutput").filter(|dir| dir.is_dir());
            if !output.is_dir() && kotlin.is_none() {
                return Err(Error::new("run.not-built")
                    .with("module", name.clone())
                    .with("path", output.display().to_string()));
            }
            if output.is_dir() {
                add(output);
            }
            for dir in kotlin.into_iter().chain(folder("resourceOutput")) {
                if dir.is_dir() {
                    add(dir);
                }
            }
        }
        for dependency in entity["dependencies"].as_array().into_iter().flatten() {
            if !runs_with(dependency["scope"].as_str().unwrap_or("compile")) {
                continue;
            }
            let target = &dependency["target"];
            let Some(target_name) = target["name"].as_str() else {
                continue;
            };
            match target["kind"].as_str() {
                Some("module") => queue.push_back(target_name.to_string()),
                Some("library") => {
                    for jar in strings(&model["libraries"][target_name]["classes"]) {
                        if let Some(path) = local(&jar) {
                            add(path);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    Ok(entries)
}

/// A version's numbers, to order JDKs: `21.0.2` → `[21, 0, 2]`.
fn numbers(version: &str) -> Vec<u32> {
    version
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse().ok())
        .collect()
}

/// What a project asks for, as a test on a major version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wanted {
    Exactly(u32),
    AtLeast(u32),
    Any,
}

impl Wanted {
    /// From a requirement's version: `21` or `>=17`.
    pub fn parse(version: &str) -> Self {
        match version.strip_prefix(">=") {
            Some(rest) => major(rest).map_or(Self::Any, Self::AtLeast),
            None => major(version).map_or(Self::Any, Self::Exactly),
        }
    }

    /// The error when no JDK meets it.
    pub fn missing(self) -> Error {
        match self {
            Self::Exactly(n) => Error::new("run.no-jdk-exactly").with("version", n),
            Self::AtLeast(n) => Error::new("run.no-jdk-at-least").with("version", n),
            Self::Any => Error::new("run.no-jdk"),
        }
    }

    fn accepts(self, jdk_major: u32) -> bool {
        match self {
            Self::Exactly(n) => jdk_major == n,
            Self::AtLeast(n) => jdk_major >= n,
            Self::Any => true,
        }
    }
}

/// What the project wants: its first requirement, else at least the module's language level.
pub fn wanted(requirements: &[Requirement], language_level: Option<&str>) -> Wanted {
    if let Some(first) = requirements.first() {
        return Wanted::parse(&first.version);
    }
    language_level
        .and_then(major)
        .map_or(Wanted::Any, Wanted::AtLeast)
}

/// The JDK of `found` to run with: the newest that meets `wanted`; with no wish, the one at
/// `java_home` if it is among them.
pub fn choose<'a>(
    found: &'a [FoundJdk],
    wanted: Wanted,
    java_home: Option<&Path>,
) -> Option<&'a FoundJdk> {
    let has_java = |jdk: &&FoundJdk| jdk.executables.contains_key("java");
    if wanted == Wanted::Any
        && let Some(home) = java_home
    {
        let real = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let home = real(home);
        if let Some(jdk) = found
            .iter()
            .filter(has_java)
            .find(|jdk| real(&jdk.home) == home)
        {
            return Some(jdk);
        }
    }
    found
        .iter()
        .filter(has_java)
        .filter(|jdk| major(&jdk.version).is_some_and(|m| wanted.accepts(m)))
        .max_by_key(|jdk| numbers(&jdk.version))
}

/// The `java` of the JDK at `home`, which the configuration names.
pub fn named_jdk(home: &str) -> Result<PathBuf> {
    let home = Path::new(home.trim());
    describe(home, "configuration")
        .and_then(|jdk| jdk.executables.get("java").cloned())
        .ok_or_else(|| Error::new("run.jdk-invalid").with("home", home.display().to_string()))
}

/// The environment the options set: `NAME=value` lines.
fn environment(lines: &[String]) -> Result<serde_json::Map<String, Value>> {
    let mut env = serde_json::Map::new();
    for line in lines {
        match line.split_once('=') {
            Some((name, value)) if !name.trim().is_empty() => {
                env.insert(name.trim().to_string(), json!(value));
            }
            _ => return Err(Error::new("run.environment-invalid").with("entry", line.clone())),
        }
    }
    Ok(env)
}

/// The launch answer for a configuration of `kind` (`application` or `jar`), run with `java`;
/// `classpath` is the main class's (unused for a JAR).
pub fn answer(kind: &str, options: &Options, java: &Path, classpath: &[PathBuf]) -> Result<Value> {
    let mut args: Vec<String> = options.vm_options.clone();
    let mut env = environment(&options.environment)?;
    match kind {
        "application" => {
            if options.main_class.trim().is_empty() {
                return Err(Error::new("run.no-main-class"));
            }
            let joined = std::env::join_paths(classpath)
                .map_err(|e| Error::new("run.classpath-invalid").with("reason", e.to_string()))?
                .to_string_lossy()
                .into_owned();
            if joined.len() > LONG_CLASSPATH {
                env.insert("CLASSPATH".into(), json!(joined));
            } else {
                args.extend(["-cp".to_string(), joined]);
            }
            args.push(options.main_class.trim().to_string());
        }
        "jar" => {
            if options.jar_path.trim().is_empty() {
                return Err(Error::new("run.no-jar"));
            }
            args.extend(["-jar".to_string(), options.jar_path.trim().to_string()]);
        }
        other => return Err(Error::new("run.type-unknown").with("type", other)),
    }
    args.extend(options.program_arguments.iter().cloned());
    let mut answer = json!({ "command": java, "args": args, "env": env });
    if !options.working_directory.trim().is_empty() {
        answer["cwd"] = json!(options.working_directory.trim());
    }
    Ok(answer)
}

/// The answer to `debug`: `launch` (the answer to `launch`) with the JVM waiting for a
/// debugger on the local `port`, attached to once it says it listens.
pub fn debug_answer(mut launch: Value, port: u16) -> Value {
    let agent =
        format!("-agentlib:jdwp=transport=dt_socket,server=y,suspend=y,address=127.0.0.1:{port}");
    if let Some(args) = launch["args"].as_array_mut() {
        args.insert(0, json!(agent));
    } else {
        launch["args"] = json!([agent]);
    }
    json!({
        "request": "attach",
        "arguments": { "hostName": "127.0.0.1", "port": port, "timeout": ATTACH_TIMEOUT_MS },
        "launch": launch,
        "waitFor": DEBUG_READY,
    })
}

/// The type of the configurations of JVMs that run already.
pub const REMOTE: &str = "remote";

#[derive(Debug, Deserialize)]
struct RemoteOptions {
    host: String,
    port: u16,
}

/// The answer to `debug` for a `remote` configuration's `options`.
pub fn remote_answer(options: &Value) -> Result<Value> {
    let remote: RemoteOptions = serde_json::from_value(options.clone())
        .map_err(|e| Error::new("run.remote-invalid").with("reason", e.to_string()))?;
    let host = remote.host.trim();
    if host.is_empty() || remote.port == 0 {
        return Err(Error::new("run.remote-invalid").with("reason", "host, port"));
    }
    Ok(json!({
        "request": "attach",
        "arguments": { "hostName": host, "port": remote.port, "timeout": ATTACH_TIMEOUT_MS },
    }))
}

/// A local port nobody listens on now.
pub fn free_port() -> Result<u16> {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .and_then(|listener| listener.local_addr())
        .map(|address| address.port())
        .map_err(|e| Error::new("run.debug.no-port").with("reason", e.to_string()))
}

#[cfg(test)]
#[path = "run_test.rs"]
mod tests;
