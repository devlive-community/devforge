//! The Maven goal run configuration type (`goal`, implementation `goal`): the `mvn` command
//! that runs a configuration's goals and phases.
//!
//! Maven is the configuration's Maven home when it names one; else the project's Maven Wrapper
//! (`mvnw` beside `.mvn/wrapper/maven-wrapper.properties`, in the working folder or a folder
//! above it inside the project); else the first Maven found on this machine (see
//! [`crate::detect`]). The command runs in the working folder (the project's by default), with
//! `JAVA_HOME` set to the configuration's JDK when it names one, else kept when it names a JDK,
//! else set to the JDK this machine uses (Maven does not start without one), and `MAVEN_OPTS`
//! to its VM options. Debugging answers the same command with Maven's JVM waiting for the `java`
//! debugger.

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_process_sdk::roots::Nested;
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// The type's id, and the implementation it names.
pub const TYPE: &str = "goal";
pub const IMPLEMENTATION: &str = "goal";
/// What a JVM writes once it waits for a debugger.
pub const DEBUG_READY: &str = "Listening for transport dt_socket at address:";

/// A configuration's options.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Options {
    /// Goals, phases and options, as on Maven's command line: `clean install -U`.
    pub goals: String,
    pub working_directory: String,
    /// Profiles to switch on (`id`) or off (`!id`).
    pub profiles: Vec<String>,
    /// System properties, `NAME=value`.
    pub properties: Vec<String>,
    pub offline: bool,
    pub skip_tests: bool,
    pub vm_options: Vec<String>,
    pub environment: Vec<String>,
    pub jdk: String,
    pub maven_home: String,
}

/// What the platform asks `launch` and `debug` with.
#[derive(Debug, Deserialize)]
pub struct LaunchArgs {
    pub project: PathBuf,
    pub configuration: Configuration,
}

#[derive(Debug, Deserialize)]
pub struct Configuration {
    #[serde(default)]
    pub options: Options,
}

/// The words of a command line: split at spaces, except inside quotes (`"a b"`, `'a b'`).
pub fn words(line: &str) -> Result<Vec<String>> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    for c in line.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => word.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                started = true;
            }
            None if c.is_whitespace() => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            None => {
                word.push(c);
                started = true;
            }
        }
    }
    if quote.is_some() {
        return Err(Error::new("maven.goals-unclosed"));
    }
    if started {
        words.push(word);
    }
    Ok(words)
}

/// Maven's arguments for `options`.
pub fn arguments(options: &Options) -> Result<Vec<String>> {
    let mut args = Vec::new();
    if options.offline {
        args.push("--offline".to_string());
    }
    let profiles: Vec<&str> = options
        .profiles
        .iter()
        .map(|profile| profile.trim())
        .filter(|profile| !profile.is_empty())
        .collect();
    if !profiles.is_empty() {
        args.push(format!("-P{}", profiles.join(",")));
    }
    for property in &options.properties {
        match property.split_once('=') {
            Some((name, value)) if !name.trim().is_empty() => {
                args.push(format!("-D{}={value}", name.trim()));
            }
            _ if !property.trim().is_empty() && !property.contains('=') => {
                args.push(format!("-D{}", property.trim()));
            }
            _ => {
                return Err(Error::new("maven.property-invalid").with("entry", property.clone()));
            }
        }
    }
    if options.skip_tests {
        args.push("-DskipTests".to_string());
    }
    let goals = words(&options.goals)?;
    if goals.is_empty() {
        return Err(Error::new("maven.no-goals"));
    }
    args.extend(goals);
    Ok(args)
}

/// The folder Maven runs in: the configured one (relative to the project), else the project's
/// Maven project (the project itself, or the one folder below it holding one).
pub fn working_folder(project: &Path, options: &Options, nested: Nested) -> PathBuf {
    let named = options.working_directory.trim();
    if !named.is_empty() {
        return project.join(named);
    }
    match crate::import::maven_roots(project, nested).as_slice() {
        [only] => only.clone(),
        _ => project.to_path_buf(),
    }
}

fn mvn_in(home: &Path) -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["mvn.cmd", "mvn.bat", "mvn"]
    } else {
        &["mvn"]
    };
    names
        .iter()
        .map(|name| home.join("bin").join(name))
        .find(|path| path.is_file())
}

/// The project's Maven Wrapper: in `folder` or a folder above it, up to `project`.
pub fn wrapper(project: &Path, folder: &Path) -> Option<PathBuf> {
    let name = if cfg!(windows) { "mvnw.cmd" } else { "mvnw" };
    let mut at = Some(folder);
    while let Some(dir) = at {
        let script = dir.join(name);
        if script.is_file() && dir.join(".mvn/wrapper/maven-wrapper.properties").is_file() {
            return Some(script);
        }
        if dir == project {
            break;
        }
        at = dir.parent().filter(|parent| parent.starts_with(project));
    }
    None
}

/// The Maven to run: the configured home's, the project's wrapper, or `found` (the first Maven
/// on this machine, asked only when needed).
pub fn maven(
    project: &Path,
    folder: &Path,
    options: &Options,
    found: impl FnOnce() -> Option<PathBuf>,
) -> Result<PathBuf> {
    let home = options.maven_home.trim();
    if !home.is_empty() {
        return mvn_in(Path::new(home))
            .ok_or_else(|| Error::new("maven.home-invalid").with("home", home));
    }
    if let Some(script) = wrapper(project, folder) {
        return Ok(script);
    }
    found().ok_or_else(|| Error::new("maven.not-installed"))
}

fn environment(lines: &[String]) -> Result<Map<String, Value>> {
    let mut env = Map::new();
    for line in lines {
        match line.split_once('=') {
            Some((name, value)) if !name.trim().is_empty() => {
                env.insert(name.trim().to_string(), json!(value));
            }
            _ => return Err(Error::new("maven.environment-invalid").with("entry", line.clone())),
        }
    }
    Ok(env)
}

pub fn is_jdk(home: &Path) -> bool {
    devforge_base::programs::is_java_home(home)
}

/// The `JAVA_HOME` a run needs when its configuration names no JDK: none while `current` (the
/// inherited one) is a JDK; else the one `located` finds (this machine's).
pub fn fallback_java_home(
    current: Option<&Path>,
    located: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    if current.is_some_and(is_jdk) {
        return None;
    }
    located().filter(|home| is_jdk(home))
}

/// The `JAVA_HOME` to run a project's Maven with: the JDK `bound` to the project, if it was given
/// one; else none while the inherited one is a JDK; else this machine's, or one of the `known`
/// (the toolchains plugin's, such as a JDK the IDE downloaded).
pub fn java_home_for(
    bound: Option<PathBuf>,
    inherited: Option<&Path>,
    located: impl FnOnce() -> Option<PathBuf>,
    known: impl FnOnce() -> Vec<PathBuf>,
) -> Option<PathBuf> {
    if let Some(home) = bound.filter(|home| is_jdk(home)) {
        return Some(home);
    }
    fallback_java_home(inherited, || {
        located()
            .filter(|home| is_jdk(home))
            .or_else(|| known().into_iter().find(|home| is_jdk(home)))
    })
}

/// The JDK this machine uses: macOS's choice, else the one behind `java` on the `PATH`.
pub fn located_java_home() -> Option<PathBuf> {
    if cfg!(target_os = "macos")
        && let Ok(out) = std::process::Command::new("/usr/libexec/java_home").output()
        && out.status.success()
    {
        let home = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !home.is_empty() {
            return Some(PathBuf::from(home));
        }
    }
    let java = if cfg!(windows) { "java.exe" } else { "java" };
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(java))
        .find(|candidate| candidate.is_file())
        .and_then(|found| std::fs::canonicalize(found).ok())
        .and_then(|real| Some(real.parent()?.parent()?.to_path_buf()))
}

/// The launch answer: `mvn` with the options' arguments in `folder`; `java_home` is the JDK
/// to set when the options name none.
pub fn answer(
    options: &Options,
    mvn: &Path,
    folder: &Path,
    java_home: Option<&Path>,
) -> Result<Value> {
    let args = arguments(options)?;
    let mut env = environment(&options.environment)?;
    let jdk = options.jdk.trim();
    if !jdk.is_empty() {
        let home = Path::new(jdk);
        let home = if home.join("Contents/Home/bin").is_dir() {
            home.join("Contents/Home")
        } else {
            home.to_path_buf()
        };
        env.insert("JAVA_HOME".into(), json!(home));
    } else if let Some(home) = java_home {
        env.insert("JAVA_HOME".into(), json!(home));
    }
    if !options.vm_options.is_empty() {
        env.insert("MAVEN_OPTS".into(), json!(options.vm_options.join(" ")));
    }
    Ok(json!({ "command": mvn, "args": args, "env": env, "cwd": folder }))
}

/// What compiles the module whose POM is `pom` (`tests`: and its tests) with the modules it
/// needs: run from the one of `roots` the module is under, with the tool window's `choices`.
pub fn build(
    roots: &[PathBuf],
    pom: &Path,
    tests: bool,
    choices: &crate::window::Options,
) -> Options {
    let folder = pom.parent().unwrap_or(pom);
    let root = roots
        .iter()
        .filter(|root| folder.starts_with(root))
        .max_by_key(|root| root.components().count())
        .map_or(folder, PathBuf::as_path);
    let phase = if tests { "test-compile" } else { "compile" };
    let goals = match folder.strip_prefix(root) {
        Ok(module) if !module.as_os_str().is_empty() => {
            format!("-q -pl \"{}\" -am {phase}", module.display())
        }
        _ => format!("-q {phase}"),
    };
    Options {
        goals,
        working_directory: root.display().to_string(),
        profiles: choices.switches(),
        offline: choices.offline,
        ..Options::default()
    }
}

/// What does `action` (`build`, `rebuild`, `clean`) with everything under the root `root`, tests
/// too, with the tool window's `choices`.
pub fn make(root: &Path, action: &str, choices: &crate::window::Options) -> Option<Options> {
    let goals = match action {
        "build" => "test-compile",
        "rebuild" => "clean test-compile",
        "clean" => "clean",
        _ => return None,
    };
    Some(Options {
        goals: goals.into(),
        working_directory: root.display().to_string(),
        profiles: choices.switches(),
        offline: choices.offline,
        ..Options::default()
    })
}

/// The answer to `debug`: `launch` with Maven's JVM waiting for a debugger on the local `port`.
pub fn debug_answer(mut launch: Value, port: u16) -> Value {
    let agent =
        format!("-agentlib:jdwp=transport=dt_socket,server=y,suspend=y,address=127.0.0.1:{port}");
    let opts = match launch["env"]["MAVEN_OPTS"].as_str() {
        Some(set) => format!("{agent} {set}"),
        None => agent,
    };
    launch["env"]["MAVEN_OPTS"] = json!(opts);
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
        .map_err(|e| Error::new("maven.debug.no-port").with("reason", e.to_string()))
}

/// The configuration the tool window runs: `goals` of the module whose POM is `pom`, with the
/// window's offline switch and profile choices. Named after the module and the goals.
pub fn from_window(
    project: &Path,
    pom: &Path,
    module: &str,
    goals: &str,
    choices: &crate::window::Options,
) -> Value {
    let folder = pom.parent().unwrap_or(project);
    let relative = folder
        .strip_prefix(project)
        .map(|path| path.display().to_string())
        .unwrap_or_else(|_| folder.display().to_string());
    json!({
        "name": format!("{module} [{goals}]"),
        "type": TYPE,
        "options": {
            "goals": goals,
            "workingDirectory": relative,
            "profiles": choices.switches(),
            "offline": choices.offline,
        },
    })
}

#[cfg(test)]
#[path = "goal_test.rs"]
mod tests;
