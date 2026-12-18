//! Importing a Gradle build through Gradle itself: the plugin's Java code
//! (`lib/gradle-bridge.jar` and Gradle's Tooling API beside it) runs on the JVM Bridge plugin's
//! sidecar (service `devforge:jvm-bridge/sidecar@1.0.0`), asks Gradle for the build's model and
//! answers it (see [`crate::import::model`]).
//!
//! An answer is kept in the plugin's data folder (`import/<hash of the root>.json`) with the
//! fingerprint of what it was made from: the build files' paths and contents, and the Gradle
//! and JDK it ran with. A build whose fingerprint changed is imported again.

use std::path::{Path, PathBuf};
use std::time::Duration;

use devforge_base::{Error, Result};
use serde_json::{Value, json};

/// The JVM Bridge plugin's sidecar service.
pub const INTERFACE: &str = "devforge:jvm-bridge/sidecar@1.0.0";
/// What the sidecar is for, as the JVM Bridge plugin keeps it.
pub const PURPOSE: &str = "import";
/// The Java method that imports.
pub const METHOD: &str = "gradle/import";
/// The longest an import may take: a first one downloads Gradle and the dependencies.
pub const TIMEOUT: Duration = Duration::from_secs(60 * 60);
/// The shape of the answers the Java code gives, part of every fingerprint: answers kept in an
/// older shape (before the tasks were listed) are asked for again.
pub const FORMAT: &str = "2";
/// The prefix of the import tasks' keys; the project follows.
pub const TASK_PREFIX: &str = "gradle-import:";

const FNV_START: u64 = 0xcbf2_9ce4_8422_2325;

fn fnv(hash: &mut u64, bytes: &[u8]) {
    for byte in bytes {
        *hash ^= u64::from(*byte);
        *hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
}

/// The fingerprint of `files` (their paths and contents) and `with` (what else decides the
/// answer: the Gradle and JDK).
pub fn fingerprint(files: &[PathBuf], with: &str) -> String {
    let mut hash = FNV_START;
    for file in files {
        fnv(&mut hash, file.display().to_string().as_bytes());
        fnv(&mut hash, &[0]);
        fnv(&mut hash, &std::fs::read(file).unwrap_or_default());
        fnv(&mut hash, &[0]);
    }
    fnv(&mut hash, with.as_bytes());
    format!("{hash:016x}")
}

/// A short name for the build at `root`, safe in a file name.
pub fn key(root: &Path) -> String {
    let mut hash = FNV_START;
    fnv(&mut hash, root.display().to_string().as_bytes());
    format!("{hash:016x}")
}

fn cache_file(data: &Path, root: &Path) -> PathBuf {
    data.join("import").join(format!("{}.json", key(root)))
}

/// The answer kept for the build at `root`, with its fingerprint.
pub fn load(data: &Path, root: &Path) -> Option<(String, Value)> {
    let text = std::fs::read_to_string(cache_file(data, root)).ok()?;
    let kept: Value = serde_json::from_str(&text).ok()?;
    let fingerprint = kept["fingerprint"].as_str()?.to_string();
    (kept["root"] == root.display().to_string()).then(|| (fingerprint, kept["answer"].clone()))
}

/// Keeps `answer` for the build at `root`.
pub fn save(data: &Path, root: &Path, fingerprint: &str, answer: &Value) -> Result<()> {
    let file = cache_file(data, root);
    let io = |e: std::io::Error| {
        Error::new("gradle.io")
            .with("path", file.display().to_string())
            .with("reason", e.to_string())
    };
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(io)?;
    }
    let kept =
        json!({ "root": root.display().to_string(), "fingerprint": fingerprint, "answer": answer });
    std::fs::write(&file, kept.to_string()).map_err(io)
}

/// The class path of the Java code: the jars in the package's `lib/`, relative to it.
pub fn classpath(plugin_dir: &Path) -> Vec<String> {
    let mut jars: Vec<String> = std::fs::read_dir(plugin_dir.join("lib"))
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".jar"))
        .map(|name| format!("lib/{name}"))
        .collect();
    jars.sort();
    jars
}

/// What the Java code is asked: the build, and the Gradle and JDK to run it with.
pub fn request(root: &Path, gradle_home: Option<&Path>, java_home: Option<&Path>) -> Value {
    let mut params = json!({ "project": root });
    if let Some(home) = gradle_home {
        params["gradleHome"] = json!(home);
    }
    if let Some(home) = java_home {
        params["javaHome"] = json!(home);
    }
    params
}

/// The JVM Bridge plugin, which tells about the calls to its sidecar.
pub const BRIDGE: &str = "org.devlive.devforge.jvm-bridge";

/// A line of an import's log from a note the JVM Bridge plugin sends about a call
/// (`{from, data: {key, method, data}}`): the task's key, the level and the text. `None` for
/// anything else.
pub fn log_line(event: &Value) -> Option<(String, String, String)> {
    let note = &event["data"];
    let key = note["key"].as_str()?;
    if event["from"] != BRIDGE || !key.starts_with(TASK_PREFIX) || note["method"] != "$/log" {
        return None;
    }
    let line = &note["data"];
    let text = line["text"].as_str()?;
    let level = line["level"]
        .as_str()
        .filter(|level| ["debug", "info", "warn", "error"].contains(level))
        .unwrap_or("info");
    Some((key.to_string(), level.to_string(), text.to_string()))
}

/// A failure as the user reads it: the plugin's own and cancellation as they are, anything
/// else (the sidecar or the bridge failing) as a failed import.
pub fn failure(error: Error) -> Error {
    let code = error.code();
    if code.starts_with("gradle.") || code == "task.cancelled" {
        return error;
    }
    Error::new("gradle.import-failed").with("reason", error.to_string())
}

#[cfg(test)]
#[path = "full_test.rs"]
mod tests;
