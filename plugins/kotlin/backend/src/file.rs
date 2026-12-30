//! Running a file by itself, in a project no build tool describes: compiled by the project's
//! Kotlin, then run by Java. The plugin's own program does both, so that what each prints shows.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{Error, Result as IoResult};
use std::path::{Path, PathBuf};
use std::process::Command;

use devforge_base::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// What the plugin's program is started with to do it, and the variable that says what.
pub const COMMAND: &str = "work";
const JOB: &str = "DEVFORGE_KOTLIN_JOB";
/// The files at the top of a project that say a build tool describes it.
const BUILDS: &[&str] = &[
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "settings.gradle",
    "settings.gradle.kts",
];

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Options {
    pub file: String,
    pub arguments: Vec<String>,
    pub vm_options: Vec<String>,
    pub working_directory: String,
    pub environment: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Job {
    kotlinc: PathBuf,
    java: PathBuf,
    file: PathBuf,
    vm_options: Vec<String>,
    arguments: Vec<String>,
}

/// Whether a build tool describes the project at `project`.
pub fn built(project: &Path) -> bool {
    BUILDS.iter().any(|file| project.join(file).is_file())
}

/// How the IDE runs the file `options` name with `kotlinc` and `java`.
pub fn launch(project: &Path, options: Options, kotlinc: &Path, java: &Path) -> Result<Value> {
    let invalid = |e: String| devforge_base::Error::new("native.io").with("reason", e);
    let job = Job {
        kotlinc: kotlinc.to_path_buf(),
        java: java.to_path_buf(),
        file: project.join(options.file.trim()),
        vm_options: options.vm_options,
        arguments: options.arguments,
    };
    let mut env = devforge_native::programs::variables(&options.environment, None)?;
    let job = serde_json::to_string(&job).map_err(|e| invalid(e.to_string()))?;
    env.insert(JOB.into(), json!(job));
    // `kotlinc` is a script that starts the Java it is told, or the first it finds.
    if let Some(home) = java.parent().and_then(Path::parent) {
        env.insert("JAVA_HOME".into(), json!(home));
    }
    let own = std::env::current_exe().map_err(|e| invalid(e.to_string()))?;
    Ok(json!({
        "command": own,
        "args": [COMMAND],
        "env": env,
        "cwd": project.join(options.working_directory.trim()),
    }))
}

/// Does what the variable [`JOB`] says; its exit code.
pub fn main() -> i32 {
    let job = std::env::var(JOB).unwrap_or_default();
    let done = serde_json::from_str::<Job>(&job)
        .map_err(Error::other)
        .and_then(|job| work(&job));
    done.unwrap_or_else(|error| {
        eprintln!("devforge-kotlin: {error}");
        1
    })
}

fn work(job: &Job) -> IoResult<i32> {
    let mut hasher = DefaultHasher::new();
    job.file.hash(&mut hasher);
    let folder = std::env::temp_dir()
        .join("devforge-kotlin")
        .join(format!("{:x}", hasher.finish()));
    std::fs::create_dir_all(&folder)?;
    let program = folder.join("program.jar");
    let compiled = Command::new(&job.kotlinc)
        .arg(&job.file)
        .args(["-include-runtime", "-d"])
        .arg(&program)
        .status()?;
    if !compiled.success() {
        return Ok(compiled.code().unwrap_or(1));
    }
    let mut java = Command::new(&job.java);
    java.args(&job.vm_options)
        .arg("-jar")
        .arg(&program)
        .args(&job.arguments)
        .env_remove(JOB);
    Ok(java.status()?.code().unwrap_or(1))
}

#[cfg(test)]
#[path = "file_test.rs"]
mod tests;
