//! `cargo xtask release-repo`: the TUF repository application updates are read from (see
//! `devforge-updater`).
//!
//! ```text
//! release-repo keygen                       print new key seeds for the four roles
//! release-repo init <dir>                   start a repository (root key needed)
//! release-repo publish <dir> [--version <v> --channel <c> [--notes <locale>=<file>]...
//!                              <os>-<arch>=<format>:<file>...] [--days <n>]
//! ```
//!
//! Keys are hex seeds in the environment: `DEVFORGE_TUF_TIMESTAMP_KEY`,
//! `DEVFORGE_TUF_SNAPSHOT_KEY`, `DEVFORGE_TUF_TARGETS_KEY`, and `DEVFORGE_TUF_ROOT_KEY` (comma
//! separated; only `init` needs it, so it can stay offline). The root is signed for a year and
//! must be signed again before then; everything else for `--days` (30 by default), so the
//! repository must be published at least that often (the scheduled refresh does). `publish`
//! with no release only signs everything again.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use devforge_plugin_repository::{RepositoryEditor, RepositoryKeys};
use devforge_plugin_sign::KeyPair;
use semver::Version;
use serde_json::json;

const DAY_MS: u64 = 86_400_000;
const ROOT_DAYS: u64 = 365;
const TARGETS: [&str; 6] = [
    "macos-aarch64",
    "macos-x86_64",
    "windows-x86_64",
    "windows-aarch64",
    "linux-x86_64",
    "linux-aarch64",
];
const FORMATS: [&str; 3] = ["macApp", "windowsInstaller", "appImage"];
const CHANNELS: [&str; 3] = ["stable", "beta", "nightly"];

pub fn run(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("keygen") => keygen(),
        Some("init") => {
            let dir = args.get(1).ok_or("usage: release-repo init <dir>")?;
            init(Path::new(dir), keys_from_env(true)?, now_ms())
        }
        Some("publish") => {
            let dir = args.get(1).ok_or("usage: release-repo publish <dir> …")?;
            let request = Request::parse(&args[2..])?;
            publish(Path::new(dir), keys_from_env(false)?, &request, now_ms())
        }
        _ => Err(
            "usage: release-repo keygen | init <dir> | publish <dir> [release] [--days <n>]".into(),
        ),
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn keygen() -> Result<(), String> {
    for role in ["ROOT", "TIMESTAMP", "SNAPSHOT", "TARGETS"] {
        let key = KeyPair::generate().map_err(|e| e.to_string())?;
        println!(
            "DEVFORGE_TUF_{role}_KEY={}  # public {}",
            key.to_secret_hex(),
            key.public().to_hex()
        );
    }
    Ok(())
}

fn key(name: &str) -> Result<KeyPair, String> {
    let text = std::env::var(name).map_err(|_| format!("{name} is not set"))?;
    KeyPair::from_secret_hex(text.trim()).map_err(|e| format!("{name}: {e}"))
}

/// The keys in the environment; the root ones only when `root` (they may be absent otherwise).
pub fn keys_from_env(root: bool) -> Result<RepositoryKeys, String> {
    let roots = match std::env::var("DEVFORGE_TUF_ROOT_KEY") {
        Ok(text) if root || !text.trim().is_empty() => text
            .split(',')
            .map(|seed| {
                KeyPair::from_secret_hex(seed.trim())
                    .map_err(|e| format!("DEVFORGE_TUF_ROOT_KEY: {e}"))
            })
            .collect::<Result<Vec<_>, _>>()?,
        _ if root => return Err("DEVFORGE_TUF_ROOT_KEY is not set".into()),
        _ => Vec::new(),
    };
    Ok(RepositoryKeys {
        root: roots,
        timestamp: key("DEVFORGE_TUF_TIMESTAMP_KEY")?,
        snapshot: key("DEVFORGE_TUF_SNAPSHOT_KEY")?,
        targets: key("DEVFORGE_TUF_TARGETS_KEY")?,
    })
}

/// Starts a repository in `dir` with nothing released, its root signed for a year.
pub fn init(dir: &Path, keys: RepositoryKeys, now: u64) -> Result<(), String> {
    if dir.join("root.json").exists() {
        return Err(format!("{} already holds a repository", dir.display()));
    }
    let mut editor = RepositoryEditor::create(dir.to_path_buf(), keys, now, ROOT_DAYS * DAY_MS)
        .map_err(|e| e.to_string())?;
    editor.publish(now).map_err(|e| e.to_string())?;
    println!(
        "started {}; build with DEVFORGE_UPDATE_ROOT set to the contents of {}",
        dir.display(),
        dir.join("1.root.json").display()
    );
    Ok(())
}

/// A file of a release: the build it is for, its format and where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artifact {
    pub target: String,
    pub format: String,
    pub file: PathBuf,
}

/// What `publish` was asked to add, if anything.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Request {
    pub version: Option<Version>,
    pub channel: Option<String>,
    pub notes: BTreeMap<String, PathBuf>,
    pub artifacts: Vec<Artifact>,
    pub days: u64,
}

impl Request {
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let mut request = Self {
            days: 30,
            ..Self::default()
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value =
                |name: &str| args.next().cloned().ok_or(format!("{name} needs a value"));
            match arg.as_str() {
                "--version" => {
                    let text = value("--version")?;
                    let text = text.strip_prefix('v').unwrap_or(&text);
                    request.version =
                        Some(Version::parse(text).map_err(|e| format!("--version: {e}"))?);
                }
                "--channel" => {
                    let channel = value("--channel")?;
                    if !CHANNELS.contains(&channel.as_str()) {
                        return Err(format!("unknown channel {channel}; one of {CHANNELS:?}"));
                    }
                    request.channel = Some(channel);
                }
                "--notes" => {
                    let text = value("--notes")?;
                    let (locale, file) = text
                        .split_once('=')
                        .ok_or("--notes takes <locale>=<file>")?;
                    request
                        .notes
                        .insert(locale.to_string(), PathBuf::from(file));
                }
                "--days" => {
                    request.days = value("--days")?
                        .parse()
                        .ok()
                        .filter(|days| (1..=365).contains(days))
                        .ok_or("--days takes 1 to 365")?;
                }
                artifact => {
                    let (target, rest) = artifact
                        .split_once('=')
                        .ok_or(format!("{artifact}: expected <os>-<arch>=<format>:<file>"))?;
                    let (format, file) = rest
                        .split_once(':')
                        .ok_or(format!("{artifact}: expected <os>-<arch>=<format>:<file>"))?;
                    if !TARGETS.contains(&target) {
                        return Err(format!("unknown build {target}; one of {TARGETS:?}"));
                    }
                    if !FORMATS.contains(&format) {
                        return Err(format!("unknown format {format}; one of {FORMATS:?}"));
                    }
                    request.artifacts.push(Artifact {
                        target: target.to_string(),
                        format: format.to_string(),
                        file: PathBuf::from(file),
                    });
                }
            }
        }
        let releasing =
            request.version.is_some() || request.channel.is_some() || !request.artifacts.is_empty();
        if releasing
            && (request.version.is_none()
                || request.channel.is_none()
                || request.artifacts.is_empty())
        {
            return Err("a release needs --version, --channel and at least one file".into());
        }
        Ok(request)
    }
}

/// Adds the release `request` names, if any, then signs the repository in `dir` again.
pub fn publish(
    dir: &Path,
    keys: RepositoryKeys,
    request: &Request,
    now: u64,
) -> Result<(), String> {
    let mut editor = RepositoryEditor::open(dir.to_path_buf(), keys, request.days * DAY_MS)
        .map_err(|e| e.to_string())?;
    if let (Some(version), Some(channel)) = (&request.version, &request.channel) {
        let mut notes = BTreeMap::new();
        for (locale, file) in &request.notes {
            let text =
                std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
            notes.insert(locale.clone(), text.trim().to_string());
        }
        for artifact in &request.artifacts {
            let name = artifact
                .file
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or(format!("{}: no file name", artifact.file.display()))?;
            let bytes = std::fs::read(&artifact.file)
                .map_err(|e| format!("{}: {e}", artifact.file.display()))?;
            let path = format!("app/{}/{version}/{name}", artifact.target);
            editor
                .add_target(
                    &path,
                    &bytes,
                    json!({ "release": { "version": version.to_string(), "channel": channel,
                                         "format": artifact.format, "notes": notes } }),
                )
                .map_err(|e| e.to_string())?;
            println!("added {path}");
        }
    }
    editor.publish(now).map_err(|e| e.to_string())?;
    println!(
        "signed {} until {} days from now",
        dir.display(),
        request.days
    );
    Ok(())
}

#[cfg(test)]
#[path = "release_repo_test.rs"]
mod tests;
