//! The Gradle task run configuration type (`task`, implementation `task`): the `gradle`
//! command that runs a configuration's tasks.
//!
//! Gradle is the configuration's Gradle home when it names one; else the build's Gradle
//! Wrapper (`gradlew` beside `gradle/wrapper/gradle-wrapper.properties`, in the working folder
//! or a folder above it inside the project); else the first Gradle found on this machine (see
//! [`crate::detect`]). The command runs in the working folder (the project's build by
//! default), with `JAVA_HOME` set to the configuration's JDK when it names one, else to the JDK
//! the plugin imports the build with (see [`crate::jdk::java_for`]) when there is one.

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_process_sdk::roots::Nested;
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// The type's id, and the implementation it names.
pub const TYPE: &str = "task";
pub const IMPLEMENTATION: &str = "task";

/// A configuration's options.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Options {
    /// Tasks and options, as on Gradle's command line: `clean build --info`.
    pub tasks: String,
    pub working_directory: String,
    /// Project properties, `NAME=value` (`-P`).
    pub properties: Vec<String>,
    /// System properties, `NAME=value` (`-D`).
    pub system_properties: Vec<String>,
    pub offline: bool,
    pub environment: Vec<String>,
    pub jdk: String,
    pub gradle_home: String,
}

/// What the platform asks `launch` with.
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
        return Err(Error::new("gradle.tasks-unclosed"));
    }
    if started {
        words.push(word);
    }
    Ok(words)
}

/// `-<flag>NAME=value` (or `-<flag>NAME`) for each of `entries`.
fn properties(flag: &str, entries: &[String], args: &mut Vec<String>) -> Result<()> {
    for entry in entries {
        match entry.split_once('=') {
            Some((name, value)) if !name.trim().is_empty() => {
                args.push(format!("-{flag}{}={value}", name.trim()));
            }
            _ if !entry.trim().is_empty() && !entry.contains('=') => {
                args.push(format!("-{flag}{}", entry.trim()));
            }
            _ => return Err(Error::new("gradle.property-invalid").with("entry", entry.clone())),
        }
    }
    Ok(())
}

/// Gradle's arguments for `options`.
pub fn arguments(options: &Options) -> Result<Vec<String>> {
    let mut args = Vec::new();
    if options.offline {
        args.push("--offline".to_string());
    }
    properties("P", &options.properties, &mut args)?;
    properties("D", &options.system_properties, &mut args)?;
    let tasks = words(&options.tasks)?;
    if tasks.is_empty() {
        return Err(Error::new("gradle.no-tasks"));
    }
    args.extend(tasks);
    Ok(args)
}

/// The folder Gradle runs in: the configured one (relative to the project), else the project's
/// build (the project itself, or the one folder below it holding one).
pub fn working_folder(project: &Path, options: &Options, nested: Nested) -> PathBuf {
    let named = options.working_directory.trim();
    if !named.is_empty() {
        return project.join(named);
    }
    match crate::import::build_roots(project, nested).as_slice() {
        [only] => only.clone(),
        _ => project.to_path_buf(),
    }
}

/// The build's Gradle Wrapper: in `folder` or a folder above it, up to `project`.
pub fn wrapper(project: &Path, folder: &Path) -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "gradlew.bat"
    } else {
        "gradlew"
    };
    let mut at = Some(folder);
    while let Some(dir) = at {
        let script = dir.join(name);
        if script.is_file()
            && dir
                .join("gradle/wrapper/gradle-wrapper.properties")
                .is_file()
        {
            return Some(script);
        }
        if dir == project {
            break;
        }
        at = dir.parent().filter(|parent| parent.starts_with(project));
    }
    None
}

/// The Gradle to run: the configured home's, the build's wrapper, or `found` (the first Gradle
/// on this machine, asked only when needed).
pub fn gradle(
    project: &Path,
    folder: &Path,
    options: &Options,
    found: impl FnOnce() -> Option<PathBuf>,
) -> Result<PathBuf> {
    let home = options.gradle_home.trim();
    if !home.is_empty() {
        let launcher = Path::new(home).join("bin").join(crate::detect::GRADLE);
        return if launcher.is_file() {
            Ok(launcher)
        } else {
            Err(Error::new("gradle.home-invalid").with("home", home))
        };
    }
    if let Some(script) = wrapper(project, folder) {
        return Ok(script);
    }
    found().ok_or_else(|| Error::new("gradle.not-installed"))
}

fn environment(lines: &[String]) -> Result<Map<String, Value>> {
    let mut env = Map::new();
    for line in lines {
        match line.split_once('=') {
            Some((name, value)) if !name.trim().is_empty() => {
                env.insert(name.trim().to_string(), json!(value));
            }
            _ => return Err(Error::new("gradle.environment-invalid").with("entry", line.clone())),
        }
    }
    Ok(env)
}

/// What compiles the Gradle project `path` (`:app`; `tests`: and its tests), whose folder is
/// `dir`, run from the one of `roots` it is under.
pub fn build(roots: &[PathBuf], path: &str, dir: &Path, tests: bool) -> Options {
    let root = roots
        .iter()
        .filter(|root| dir.starts_with(root))
        .max_by_key(|root| root.components().count())
        .map_or(dir, PathBuf::as_path);
    let task = if tests { "testClasses" } else { "classes" };
    Options {
        tasks: format!("-q \"{}:{task}\"", path.trim_end_matches(':')),
        working_directory: root.display().to_string(),
        ..Options::default()
    }
}

/// What does `action` (`build`, `rebuild`, `clean`) with every project of the build at `root`,
/// tests too; `offline`: from Gradle's caches alone.
pub fn make(root: &Path, action: &str, offline: bool) -> Option<Options> {
    let tasks = match action {
        "build" => "classes testClasses",
        "rebuild" => "clean classes testClasses",
        "clean" => "clean",
        _ => return None,
    };
    Some(Options {
        tasks: tasks.into(),
        working_directory: root.display().to_string(),
        offline,
        ..Options::default()
    })
}

/// The launch answer: `gradle` with the options' arguments in `folder`; `java_home` is the JDK
/// to set when the options name none.
pub fn answer(
    options: &Options,
    gradle: &Path,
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
    Ok(json!({ "command": gradle, "args": args, "env": env, "cwd": folder }))
}

/// The configuration the tool window runs: the task `path` of the build at `build`, with the
/// window's offline switch. Named after the build and the task.
pub fn from_window(project: &Path, build: &Path, path: &str, offline: bool) -> Value {
    let relative = build
        .strip_prefix(project)
        .map(|path| path.display().to_string())
        .unwrap_or_else(|_| build.display().to_string());
    let name = build
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    json!({
        "name": format!("{name} [{path}]"),
        "type": TYPE,
        "options": {
            "tasks": path,
            "workingDirectory": relative,
            "offline": offline,
        },
    })
}

#[cfg(test)]
#[path = "task_test.rs"]
mod tests;
