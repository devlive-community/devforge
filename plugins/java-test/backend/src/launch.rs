//! The JUnit run configuration type (`junit`, implementation `tests`) this plugin contributes:
//! the `java` command that runs the runner (`lib/junit-runner.jar`) on the tests' class path.
//!
//! A configuration runs the tests of a class (`scope = class`), one method (`method`), a
//! package (`package`) or a whole module (`module`); asked to run only some tests (their ids,
//! from an earlier run), it runs those. The module is the one the configuration names, else
//! the one whose test sources hold the class or package (see [`crate::model`]).
//!
//! The JDK is the one the configuration names (`jdk`, a JDK folder), else the one the JVM plugin
//! runs programs of the project with, else the one `JAVA_HOME`
//! names, else `java` on the `PATH`. Debugging answers the same command with the JVM waiting
//! for a debugger, which the `java` debugger attaches to.

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};

/// The implementation the type names.
pub const IMPLEMENTATION: &str = "tests";
/// A classpath longer than this goes in `CLASSPATH`, out of the command line's way.
pub const LONG_CLASSPATH: usize = 8_000;
/// What a JVM writes once it waits for a debugger.
pub const DEBUG_READY: &str = "Listening for transport dt_socket at address:";
/// The runner's main class.
pub const RUNNER: &str = "org.devlive.devforge.test.Runner";

/// A configuration's options.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Options {
    pub scope: String,
    pub class_name: String,
    pub method_name: String,
    pub package_name: String,
    pub module: String,
    pub vm_options: Vec<String>,
    pub working_directory: String,
    pub environment: Vec<String>,
    pub jdk: String,
    /// Only of benchmarks: JMH's own arguments, and a short, rough run.
    pub jmh_arguments: Vec<String>,
    pub quick: bool,
}

/// What the platform asks `launch`, `debug` and `locate` with.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchArgs {
    pub project: PathBuf,
    pub configuration: Configuration,
    /// The only tests to run, by id.
    #[serde(default)]
    pub tests: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct Configuration {
    #[serde(default)]
    pub options: Options,
}

/// The runner's arguments: what to run.
pub fn runner_args(
    options: &Options,
    tests: &[String],
    test_classes: &[PathBuf],
) -> Result<Vec<String>> {
    let pair = |option: &str, value: &str| vec![option.to_string(), value.to_string()];
    if !tests.is_empty() {
        return Ok(tests.iter().flat_map(|id| pair("--id", id)).collect());
    }
    let class = options.class_name.trim();
    let roots = || {
        test_classes
            .iter()
            .flat_map(|dir| pair("--root", &dir.display().to_string()))
    };
    match options.scope.as_str() {
        "class" | "" => {
            if class.is_empty() {
                return Err(Error::new("java-test.no-class"));
            }
            Ok(pair("--class", class))
        }
        "method" => {
            let method = options.method_name.trim();
            if class.is_empty() {
                return Err(Error::new("java-test.no-class"));
            }
            if method.is_empty() {
                return Err(Error::new("java-test.no-method"));
            }
            Ok(pair("--method", &format!("{class}#{method}")))
        }
        "package" => {
            let package = options.package_name.trim();
            if package.is_empty() {
                return Err(Error::new("java-test.no-package"));
            }
            let mut args = pair("--package", package);
            args.extend(roots());
            Ok(args)
        }
        "module" => Ok(roots().collect()),
        other => Err(Error::new("java-test.scope-unknown").with("scope", other)),
    }
}

/// The `java` to run with: the configuration's JDK, else `JAVA_HOME`'s, else the `PATH`'s.
pub fn java(options: &Options, java_home: Option<&Path>) -> Result<PathBuf> {
    let exe = if cfg!(windows) { "java.exe" } else { "java" };
    if !options.jdk.trim().is_empty() {
        let home = Path::new(options.jdk.trim());
        let java = [
            home.join("bin").join(exe),
            home.join("Contents/Home/bin").join(exe),
        ]
        .into_iter()
        .find(|path| path.is_file());
        return java.ok_or_else(|| {
            Error::new("java-test.jdk-invalid").with("home", home.display().to_string())
        });
    }
    if let Some(java) = java_home
        .map(|home| home.join("bin").join(exe))
        .filter(|path| path.is_file())
    {
        return Ok(java);
    }
    Ok(PathBuf::from("java"))
}

/// The environment the options set: `NAME=value` lines.
fn environment(lines: &[String]) -> Result<serde_json::Map<String, Value>> {
    let mut env = serde_json::Map::new();
    for line in lines {
        match line.split_once('=') {
            Some((name, value)) if !name.trim().is_empty() => {
                env.insert(name.trim().to_string(), json!(value));
            }
            _ => {
                return Err(Error::new("java-test.environment-invalid").with("entry", line.clone()));
            }
        }
    }
    Ok(env)
}

/// The launch answer: `java` running the runner with `runner` arguments on `classpath`.
pub fn answer(
    options: &Options,
    java: &Path,
    classpath: &[PathBuf],
    runner: Vec<String>,
) -> Result<Value> {
    command(options, java, classpath, RUNNER, runner)
}

/// `java` running the class `main` with `arguments` on `classpath`.
pub fn command(
    options: &Options,
    java: &Path,
    classpath: &[PathBuf],
    main: &str,
    arguments: Vec<String>,
) -> Result<Value> {
    let mut args: Vec<String> = options.vm_options.clone();
    let mut env = environment(&options.environment)?;
    let joined = std::env::join_paths(classpath)
        .map_err(|e| Error::new("java-test.classpath-invalid").with("reason", e.to_string()))?
        .to_string_lossy()
        .into_owned();
    if joined.len() > LONG_CLASSPATH {
        env.insert("CLASSPATH".into(), json!(joined));
    } else {
        args.extend(["-cp".to_string(), joined]);
    }
    args.push(main.to_string());
    args.extend(arguments);
    let mut answer = json!({ "command": java, "args": args, "env": env });
    if !options.working_directory.trim().is_empty() {
        answer["cwd"] = json!(options.working_directory.trim());
    }
    Ok(answer)
}

/// The answer to `debug`: `launch` with the JVM waiting for a debugger on the local `port`.
pub fn debug_answer(mut launch: Value, port: u16) -> Value {
    let agent =
        format!("-agentlib:jdwp=transport=dt_socket,server=y,suspend=y,address=127.0.0.1:{port}");
    if let Some(args) = launch["args"].as_array_mut() {
        args.insert(0, json!(agent));
    }
    json!({
        "request": "attach",
        "arguments": { "hostName": "127.0.0.1", "port": port, "timeout": 30_000 },
        "launch": launch,
        "waitFor": DEBUG_READY,
    })
}

/// A local port nobody listens on now.
pub fn free_port() -> Result<u16> {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .and_then(|listener| listener.local_addr())
        .map(|address| address.port())
        .map_err(|e| Error::new("java-test.debug.no-port").with("reason", e.to_string()))
}

#[cfg(test)]
#[path = "launch_test.rs"]
mod tests;
