//! The SDKs of a language, as the toolchains plugin keeps them: what its providers find on this
//! computer, and the one a project uses.
//!
//! A provider looks through [`Place`]s, asks each program it finds what it is ([`ask`]) and
//! answers with [`answer`]. What a project uses is asked of the service [`REGISTRY`] (`bound`,
//! `{project, kind}`), whose answer [`program`] reads.

use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::chosen::within;

/// The service of the toolchains plugin that knows what a project uses.
pub const REGISTRY: &str = "devforge:toolchains/registry@1.0.0";
/// How long it may take to answer.
pub const REGISTRY_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a program may take to say what it is; the system may check one first that never ran.
const ASK_TIMEOUT: Duration = Duration::from_secs(30);
/// How much of what it says is read, in bytes.
const OUTPUT_LIMIT: u64 = 8 << 20;
/// Folders many programs share, which say nothing about one of them.
const SHARED: &[&str] = &["/", "/usr", "/usr/local", "/opt/homebrew", "/opt/local"];

/// A folder with programs, and how it was found: `PATH`, `pyenv`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub how: &'static str,
    pub folder: PathBuf,
}

/// An SDK on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sdk {
    /// Who made it, where there are several.
    pub vendor: Option<String>,
    /// As it says itself; see [`version`].
    pub version: String,
    /// Its architecture, by any of its names; that of this program when empty.
    pub arch: String,
    pub home: PathBuf,
    /// Its programs by their names.
    pub programs: Vec<(&'static str, PathBuf)>,
}

/// The folders of the `PATH`.
pub fn on_path() -> Vec<Place> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|folder| Place {
            how: "PATH",
            folder,
        })
        .collect()
}

/// The folder `inner` of each folder in `parent`, as version managers keep versions beside each
/// other; the last by name first.
pub fn beside(how: &'static str, parent: &Path, inner: &str) -> Vec<Place> {
    let entries = std::fs::read_dir(parent).into_iter().flatten().flatten();
    let mut folders: Vec<PathBuf> = entries
        .map(|entry| entry.path().join(inner))
        .filter(|folder| folder.is_dir())
        .collect();
    folders.sort();
    folders
        .into_iter()
        .rev()
        .map(|folder| Place { how, folder })
        .collect()
}

/// Every program called one of `names` in `places`, each once.
pub fn programs_in(names: &[&str], places: &[Place]) -> Vec<(&'static str, PathBuf)> {
    let mut found: Vec<(&'static str, PathBuf)> = Vec::new();
    for place in places {
        for program in within(names, [place.folder.clone()]) {
            if !stands_in(&program) && found.iter().all(|(_, known)| *known != program) {
                found.push((place.how, program));
            }
        }
    }
    found
}

/// Whether macOS has only a stand-in at `program`, which offers to install Xcode's tools.
pub fn stands_in(program: &Path) -> bool {
    cfg!(target_os = "macos") && program.starts_with("/usr/bin")
}

/// Whether many programs share the folder `home`.
pub fn shared(home: &Path) -> bool {
    SHARED.iter().any(|shared| home == Path::new(shared))
}

/// What `program` writes when it is started with `args`, away from any project; none when it
/// fails or takes too long.
pub fn ask(program: &Path, args: &[&str]) -> Option<String> {
    ask_without(program, args, &[])
}

/// As [`ask`], without the `variables` of the environment, which are about another SDK.
pub fn ask_without(program: &Path, args: &[&str], variables: &[&str]) -> Option<String> {
    let mut command = Command::new(program);
    for variable in variables {
        command.env_remove(variable);
    }
    command.args(args).current_dir(std::env::temp_dir());
    let (status, text) = output(&mut command)?;
    status.success().then(|| text.trim().to_string())
}

/// How `command` ended and what it wrote; none when it could not be started, or was stopped
/// because it took too long or wrote without end.
pub fn output(command: &mut Command) -> Option<(ExitStatus, String)> {
    devforge_base::programs::quiet(command);
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let out = child.stdout.take()?;
    // Read while it runs: it waits for that once it wrote more than a pipe holds.
    let read = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = out.take(OUTPUT_LIMIT + 1).read_to_end(&mut bytes);
        read.ok().map(|_| bytes)
    });
    let began = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if began.elapsed() < ASK_TIMEOUT => {
                std::thread::sleep(Duration::from_millis(5));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let bytes = read.join().ok()??;
    let whole = bytes.len() as u64 <= OUTPUT_LIMIT;
    whole.then(|| (status, String::from_utf8_lossy(&bytes).into_owned()))
}

/// The version in `text` the way toolchains are compared: numbers with dots, and what comes
/// before a release after a `-`: `3.15.0a1` is `3.15.0-a1`, `go1.23rc2` is `1.23-rc2`.
pub fn version(text: &str) -> Option<String> {
    let start = text.find(|c: char| c.is_ascii_digit())?;
    let text = text[start..].split_whitespace().next()?;
    let end = text
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(text.len());
    let numbers = text[..end].trim_end_matches('.');
    let label: String = text[end..]
        .trim_start_matches(['-', '.', '_'])
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();
    // `3.12.3+` is built from what came after it, `1.2.3+4` a build of it.
    Some(if label.is_empty() {
        numbers.to_string()
    } else {
        format!("{numbers}-{label}")
    })
}

/// The name toolchains have for an architecture.
fn arch(name: &str) -> &'static str {
    let name = if name.is_empty() {
        std::env::consts::ARCH
    } else {
        name
    };
    match name.to_ascii_lowercase().as_str() {
        "arm64" | "aarch64" => "aarch64",
        "x86" | "ia32" | "386" | "i386" | "i586" | "i686" => "x86",
        "arm" | "armv7l" | "armv7" | "arm32" => "arm32",
        "riscv64" | "riscv64gc" => "riscv64",
        "ppc64le" | "powerpc64le" => "ppc64le",
        "s390x" => "s390x",
        _ => "x64",
    }
}

impl Sdk {
    /// It as the toolchains plugin takes it.
    pub fn toolchain(&self, kind: &str, how: &str) -> Value {
        let programs: Map<String, Value> = self
            .programs
            .iter()
            .map(|(name, path)| ((*name).to_string(), json!(path)))
            .collect();
        json!({
            "kind": kind,
            "vendor": self.vendor,
            "version": self.version,
            "arch": arch(&self.arch),
            "home": self.home,
            "source": { "type": "detected", "how": how },
            "executables": programs,
        })
    }
}

/// What `candidates` are, as `describe` tells; each once, the first way it was found.
pub fn answer(
    kind: &str,
    candidates: &[(&'static str, PathBuf)],
    describe: &(dyn Fn(&Path) -> Option<Sdk> + Sync),
) -> Value {
    let described: Vec<Option<Sdk>> = std::thread::scope(|scope| {
        let asked: Vec<_> = candidates
            .iter()
            .map(|(_, program)| scope.spawn(move || describe(program)))
            .collect();
        asked
            .into_iter()
            .map(|answer| answer.join().ok().flatten())
            .collect()
    });
    let mut homes = BTreeSet::new();
    let toolchains: Vec<Value> = candidates
        .iter()
        .zip(described)
        .filter_map(|((how, _), sdk)| Some((how, sdk?)))
        .filter(|(_, sdk)| {
            let home = std::fs::canonicalize(&sdk.home);
            homes.insert(home.unwrap_or_else(|_| sdk.home.clone()))
        })
        .map(|(how, sdk)| sdk.toolchain(kind, how))
        .collect();
    json!({ "toolchains": toolchains })
}

/// The program `name` of the SDK a project uses, given the registry's answer; none without one.
pub fn program(bound: &Value, name: &str) -> Option<PathBuf> {
    let path = PathBuf::from(bound["executables"][name].as_str()?);
    path.is_file().then_some(path)
}

#[cfg(test)]
#[path = "sdk_test.rs"]
mod tests;
