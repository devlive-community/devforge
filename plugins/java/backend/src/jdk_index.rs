//! The JDK's shared index: when a project opens, the stub indexes of the JDK's classes are
//! mounted in it, so goto and the plugin's lookups know the JDK's types as they know the
//! project's.
//!
//! The JDK is the one `JAVA_HOME` names, else the one `java` on the `PATH` belongs to (on
//! macOS, else the one `/usr/libexec/java_home` names). Its bundle is mounted when the IDE
//! has it or can download it; otherwise it is built from the JDK's classes as a background
//! task, once for every project that uses the same JDK, then mounted.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use devforge_base::{Error, Result};
use devforge_java_stubs::{INDEXES, JdkClasses, jdk_bundle, jdk_key};
use devforge_process_sdk::Host;
use serde::Deserialize;
use serde_json::{Value, json};

/// The task building a bundle, titled with the plugin's text.
pub const TASK_TITLE: &str = "task.jdkIndex";
/// Progress is told at most this often.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);

/// Held while a bundle is built, so a second project waits for it instead of building it too.
static BUILDING: Mutex<()> = Mutex::new(());

#[derive(Debug, Deserialize)]
struct Opened {
    project: String,
}

#[derive(Debug, Deserialize)]
struct Located {
    path: PathBuf,
    versions: HashMap<String, u32>,
}

/// Mounts the JDK's bundle in the project of a `platform.project.opened` event, off the
/// thread events come on.
pub fn project_opened(host: &Host, event: Value) {
    let Ok(Opened { project }) = serde_json::from_value(event) else {
        return;
    };
    let host = host.clone();
    std::thread::spawn(move || {
        let Some(home) = jdk_home() else {
            return;
        };
        if let Err(error) = mount(&host, Path::new(&project), &home) {
            eprintln!("devforge-java: the JDK index was not mounted: {error}");
        }
    });
}

/// Told how far a build got (0–1); an error it gives stops the build.
pub type Progress<'a> = dyn FnMut(f32) -> Result<()> + 'a;

/// What mounting needs of the IDE: its requests, and a background task to build in.
pub trait Kernel {
    fn request(&self, method: &str, params: Value) -> Result<Value>;

    /// Runs `work` as the background task `key`, which tells how far it got (0–1).
    fn task(
        &self,
        key: &str,
        params: Value,
        work: &mut dyn FnMut(&mut Progress<'_>) -> Result<()>,
    ) -> Result<()>;
}

impl Kernel for Host {
    fn request(&self, method: &str, params: Value) -> Result<Value> {
        Host::request(self, method, params)
    }

    fn task(
        &self,
        key: &str,
        params: Value,
        work: &mut dyn FnMut(&mut Progress<'_>) -> Result<()>,
    ) -> Result<()> {
        let task = self.start_task(key, TASK_TITLE, params, false)?;
        let _ = task.log("info", key);
        let mut told = Instant::now();
        let outcome = work(&mut |share| {
            if told.elapsed() >= PROGRESS_EVERY {
                told = Instant::now();
                task.progress(Some(share), None)?;
            }
            Ok(())
        });
        match outcome {
            Ok(()) => task.succeed(),
            Err(error) => {
                task.fail(&error)?;
                Err(error)
            }
        }
    }
}

/// Mounts the bundle of the JDK at `home` in the project at `root`, building it first when
/// the IDE has none.
pub fn mount(kernel: &dyn Kernel, root: &Path, home: &Path) -> Result<()> {
    let key = jdk_key(home)?;
    // The bundle names classes relative to the JDK's folder.
    let request = json!({
        "root": root.display().to_string(),
        "key": key,
        "base": home.display().to_string(),
    });
    let mounted = || -> Result<bool> {
        let answer = kernel.request("index/shared/mount", request.clone())?;
        Ok(answer.get("mounted").and_then(Value::as_bool) == Some(true))
    };
    if mounted()? {
        return Ok(());
    }
    let _building = BUILDING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    // Another project may have built it while this one waited.
    if mounted()? {
        return Ok(());
    }
    let located: Located =
        serde_json::from_value(kernel.request("index/shared/locate", json!({ "key": key }))?)
            .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))?;
    let versions: Vec<(String, u32)> = INDEXES
        .iter()
        .filter_map(|id| Some((id.to_string(), *located.versions.get(*id)?)))
        .collect();
    if versions.is_empty() {
        return Ok(());
    }
    kernel.task(
        &format!("jdk-index:{key}"),
        json!({ "jdk": home.display().to_string() }),
        &mut |progress| {
            jdk_bundle(home, &key, &versions, progress)?
                .write(&located.path, env!("CARGO_PKG_VERSION"))
        },
    )?;
    mounted()?;
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BuildArgs {
    kind: String,
    input: PathBuf,
    dir: PathBuf,
    versions: HashMap<String, u32>,
}

/// `buildShared` of the shared index point: `{kind: "jdk", input, dir, versions}` builds the
/// bundle of the JDK at `input` into `dir`, of the stub indexes at `versions`, and answers
/// `{key, path, files}`.
pub fn build_shared(args: Value) -> Result<Value> {
    let args: BuildArgs = serde_json::from_value(args)
        .map_err(|e| Error::new("plugin.args.invalid").with("reason", e.to_string()))?;
    if args.kind != "jdk" {
        return Err(Error::new("java.shared.kind-unsupported").with("kind", args.kind));
    }
    let versions: Vec<(String, u32)> = INDEXES
        .iter()
        .filter_map(|id| Some((id.to_string(), *args.versions.get(*id)?)))
        .collect();
    if versions.is_empty() {
        return Err(Error::new("java.shared.no-indexes"));
    }
    let key = jdk_key(&args.input)?;
    let bundle = jdk_bundle(&args.input, &key, &versions, &mut |_| Ok(()))?;
    let path = args.dir.join(format!("{key}.dfsi"));
    bundle.write(&path, env!("CARGO_PKG_VERSION"))?;
    Ok(json!({ "key": key, "path": path, "files": bundle.files() }))
}

/// The JDK projects compile against when they name none.
pub fn jdk_home() -> Option<PathBuf> {
    let is_jdk = |home: &Path| JdkClasses::of(home).is_ok();
    if let Some(home) = std::env::var_os("JAVA_HOME").map(PathBuf::from)
        && is_jdk(&home)
    {
        return Some(home);
    }
    let java = if cfg!(windows) { "java.exe" } else { "java" };
    for dir in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
        let Ok(real) = std::fs::canonicalize(dir.join(java)) else {
            continue;
        };
        // `<home>/bin/java`, or `<home>/jre/bin/java` in a JDK 8.
        for home in real.ancestors().skip(2).take(2) {
            if is_jdk(home) {
                return Some(home.to_path_buf());
            }
        }
    }
    if cfg!(target_os = "macos") {
        let output = std::process::Command::new("/usr/libexec/java_home")
            .output()
            .ok()?;
        let home = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
        if output.status.success() && is_jdk(&home) {
            return Some(home);
        }
    }
    None
}

#[cfg(test)]
#[path = "jdk_index_test.rs"]
mod tests;
