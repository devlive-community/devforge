//! `cargo xtask plugin-repo`: the TUF repository of the marketplace (see
//! `devforge-plugin-repository`), and the catalog its download service imports.
//!
//! ```text
//! plugin-repo keygen <folder>               write new keys for the four roles
//! plugin-repo init <dir> --keys <folder>    start a repository; needs the root key
//! plugin-repo publish <dir> --from <bundles>... [--source <repository>]... --texts <language pack>...
//!                     --catalog <file> --commit <hash> --generation <n> [--days <n>]
//! ```
//!
//! `--from` names what `bundle-plugins --all --release` assembled, once per kind of computer it
//! was built on: a package holds the programs for all of them. A version published once stays as
//! it is; publishing changed plugin sources (`--source`, this repository by default) under the
//! same version is refused, for its version to be raised. `publish` without `--from` only signs
//! everything again, as must happen every `--days` (90 by default).
//!
//! The root key is needed to start the repository only and stays offline. `publish` reads the
//! hex seeds of the others from `DEVFORGE_PLUGINS_TIMESTAMP_KEY`, `DEVFORGE_PLUGINS_SNAPSHOT_KEY`
//! and `DEVFORGE_PLUGINS_TARGETS_KEY`.
//!
//! What was added is written to `<dir>/added.txt`, a path of the repository per line.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use devforge_plugin_manager::PackageBuilder;
use devforge_plugin_manifest::{Edition, Manifest};
use devforge_plugin_repository::{RepositoryEditor, RepositoryKeys, Texts};
use devforge_plugin_sign::KeyPair;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::shell::repo_root;

const USAGE: &str = "usage: plugin-repo keygen <folder> | init <dir> --keys <folder> | publish <dir> [--from <bundles>]... [--source <repository>]... [--texts <language pack>]... --catalog <file> --commit <hash> --generation <n> [--days <n>]";
const DAY_MS: u64 = 86_400_000;
/// The root is signed for long: replacing it needs the offline key.
const ROOT_DAYS: u64 = 3650;
const ROLES: [&str; 4] = ["root", "timestamp", "snapshot", "targets"];
/// The application of the download service.
const APP: &str = "devforge";

pub fn run(args: &[String]) -> Result<(), String> {
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["keygen", folder] => keygen(Path::new(folder)),
        ["init", dir, "--keys", folder] => {
            init(Path::new(dir), keys_in(Path::new(folder))?, now_ms())
        }
        ["publish", dir, ..] => {
            let request = Request::parse(&args[2..])?;
            publish(Path::new(dir), keys_from_env()?, &request, now_ms())
        }
        _ => Err(USAGE.into()),
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

/// Writes a key per role to `folder`, readable by its owner only; none is ever replaced.
pub fn keygen(folder: &Path) -> Result<(), String> {
    fs::create_dir_all(folder).map_err(|e| format!("cannot create {}: {e}", folder.display()))?;
    for role in ROLES {
        let path = folder.join(format!("{role}.key"));
        let key = KeyPair::generate().map_err(|e| e.to_string())?;
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options
            .open(&path)
            .and_then(|mut file| writeln!(file, "{}", key.to_secret_hex()))
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        println!(
            "wrote {} (public {})",
            path.display(),
            key.public().to_hex()
        );
    }
    Ok(())
}

fn keys_in(folder: &Path) -> Result<RepositoryKeys, String> {
    let key = |role: &str| {
        let path = folder.join(format!("{role}.key"));
        let text = String::from_utf8_lossy(&read(&path)?).trim().to_string();
        KeyPair::from_secret_hex(&text).map_err(|e| format!("{}: {e}", path.display()))
    };
    Ok(RepositoryKeys {
        root: vec![key("root")?],
        timestamp: key("timestamp")?,
        snapshot: key("snapshot")?,
        targets: key("targets")?,
    })
}

fn keys_from_env() -> Result<RepositoryKeys, String> {
    let key = |role: &str| {
        let name = format!("DEVFORGE_PLUGINS_{role}_KEY");
        let text = std::env::var(&name).map_err(|_| format!("{name} is not set"))?;
        KeyPair::from_secret_hex(text.trim()).map_err(|e| format!("{name}: {e}"))
    };
    Ok(RepositoryKeys {
        root: Vec::new(),
        timestamp: key("TIMESTAMP")?,
        snapshot: key("SNAPSHOT")?,
        targets: key("TARGETS")?,
    })
}

/// Starts a repository in `dir` that offers nothing yet.
pub fn init(dir: &Path, keys: RepositoryKeys, now: u64) -> Result<(), String> {
    if dir.join("root.json").exists() {
        return Err(format!("{} already holds a repository", dir.display()));
    }
    let mut editor = RepositoryEditor::create(dir.to_path_buf(), keys, now, ROOT_DAYS * DAY_MS)
        .map_err(|e| e.to_string())?;
    editor.publish(now).map_err(|e| e.to_string())?;
    println!(
        "started {}; build with DEVFORGE_MARKETPLACE_ROOT set to the contents of {}",
        dir.display(),
        dir.join("1.root.json").display()
    );
    Ok(())
}

/// What `publish` was asked.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Request {
    pub from: Vec<PathBuf>,
    pub sources: Vec<PathBuf>,
    pub texts: Vec<PathBuf>,
    pub catalog: PathBuf,
    pub commit: String,
    pub generation: u64,
    pub days: u64,
}

impl Request {
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let mut request = Self {
            days: 90,
            ..Self::default()
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let value = args.next().ok_or(format!("{arg} needs a value"))?;
            match arg.as_str() {
                "--from" => request.from.push(value.into()),
                "--source" => request.sources.push(value.into()),
                "--texts" => request.texts.push(value.into()),
                "--catalog" => request.catalog = value.into(),
                "--commit" => request.commit.clone_from(value),
                "--generation" => {
                    request.generation = value
                        .parse()
                        .map_err(|_| "--generation takes a number".to_string())?;
                }
                "--days" => {
                    request.days = value
                        .parse()
                        .ok()
                        .filter(|days| (1..=365).contains(days))
                        .ok_or("--days takes 1 to 365")?;
                }
                _ => return Err(USAGE.into()),
            }
        }
        let hash = request.commit.len() == 40
            && request
                .commit
                .chars()
                .all(|c| matches!(c, '0'..='9' | 'a'..='f'));
        if request.catalog.as_os_str().is_empty() || !hash || request.generation == 0 {
            return Err(
                "publish needs --catalog, --commit (40 hex digits) and --generation".into(),
            );
        }
        if request.sources.is_empty() {
            request.sources.push(repo_root());
        }
        Ok(request)
    }
}

/// The plugins assembled in the folder `bundles`, by id.
fn bundled(bundles: &Path) -> Result<BTreeMap<String, PathBuf>, String> {
    let listing =
        fs::read_dir(bundles).map_err(|e| format!("cannot read {}: {e}", bundles.display()))?;
    Ok(listing
        .flatten()
        .filter(|entry| entry.path().join("plugin.toml").is_file())
        .map(|entry| {
            (
                entry.file_name().to_string_lossy().to_string(),
                entry.path(),
            )
        })
        .collect())
}

fn files_of(
    folder: &Path,
    prefix: &str,
    found: &mut BTreeMap<String, PathBuf>,
) -> Result<(), String> {
    let listing =
        fs::read_dir(folder).map_err(|e| format!("cannot read {}: {e}", folder.display()))?;
    for entry in listing {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
        if entry.path().is_dir() {
            files_of(&entry.path(), &format!("{name}/"), found)?;
        } else {
            found.entry(name).or_insert_with(|| entry.path());
        }
    }
    Ok(())
}

/// A package as it is published.
#[derive(Debug)]
pub struct Packed {
    pub manifest: Manifest,
    pub bytes: Vec<u8>,
    /// Its `locales/`, by path.
    pub texts: BTreeMap<String, Vec<u8>>,
}

/// One package of the same plugin assembled in `folders` on several kinds of computers. What all
/// have (texts, jars) is taken from the first.
pub fn package(folders: &[PathBuf]) -> Result<Packed, String> {
    let mut files = BTreeMap::new();
    for folder in folders {
        files_of(folder, "", &mut files)?;
    }
    let mut builder = PackageBuilder::new();
    let mut texts = BTreeMap::new();
    for (path, file) in files {
        let bytes = read(&file)?;
        if path.starts_with("locales/") {
            texts.insert(path.clone(), bytes.clone());
        }
        // Artifacts of a build lose who may run them on their way here.
        let added = if path.starts_with("bin/") {
            builder.executable(&path, bytes).map(drop)
        } else {
            builder.file(&path, bytes).map(drop)
        };
        added.map_err(|e| e.to_string())?;
    }
    let manifest = builder.manifest().map_err(|e| e.to_string())?;
    let written = builder
        .write(std::io::Cursor::new(Vec::new()))
        .map_err(|e| e.to_string())?;
    Ok(Packed {
        manifest,
        bytes: written.into_inner(),
        texts,
    })
}

fn strings(bytes: &[u8], what: &str) -> Result<BTreeMap<String, String>, String> {
    serde_json::from_slice(bytes).map_err(|e| format!("{what}: {e}"))
}

/// What the plugin `manifest` says of itself in English and in the languages of `packs`.
fn texts_of(
    manifest: &Manifest,
    own: &BTreeMap<String, Vec<u8>>,
    packs: &[PathBuf],
) -> Result<Texts, String> {
    let name = &manifest.plugin.name;
    let description = name
        .strip_suffix(".name")
        .map(|base| format!("{base}.description"));
    let pick = |messages: &BTreeMap<String, String>| {
        let mut texts = BTreeMap::new();
        if let Some(text) = messages.get(name) {
            texts.insert("name".to_string(), text.clone());
        }
        if let Some(text) = description.as_ref().and_then(|key| messages.get(key)) {
            texts.insert("description".to_string(), text.clone());
        }
        texts
    };
    let mut texts = Texts::new();
    if let Some(bytes) = own.get("locales/en.json") {
        texts.insert("en".to_string(), pick(&strings(bytes, "locales/en.json")?));
    }
    for pack in packs {
        let path = pack.join("plugin.toml");
        let text = String::from_utf8_lossy(&read(&path)?).to_string();
        let declared = Manifest::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        let Some(language) = &declared.language_pack else {
            return Err(format!("{} is no language pack", pack.display()));
        };
        let Some(target) = language.targets.iter().find(|t| &t.plugin == manifest.id()) else {
            continue;
        };
        let file = pack.join(&target.file);
        let found = pick(&strings(&read(&file)?, &file.display().to_string())?);
        if !found.is_empty() {
            texts.insert(language.locale.to_string(), found);
        }
    }
    Ok(texts)
}

/// What git calls the committed sources of each plugin in `repository`, by plugin id.
fn source_trees(repository: &Path) -> Result<BTreeMap<String, String>, String> {
    let plugins = repository.join("plugins");
    let listing =
        fs::read_dir(&plugins).map_err(|e| format!("cannot read {}: {e}", plugins.display()))?;
    let mut trees = BTreeMap::new();
    for entry in listing.flatten() {
        let Ok(text) = fs::read_to_string(entry.path().join("plugin.toml")) else {
            continue;
        };
        let id = crate::bundle::parse_manifest(&text)?.id;
        let folder = entry.file_name().to_string_lossy().to_string();
        let output = Command::new("git")
            .arg("-C")
            .arg(repository)
            .args(["rev-parse", &format!("HEAD:./plugins/{folder}")])
            .output()
            .map_err(|e| format!("cannot run git: {e}"))?;
        if !output.status.success() {
            return Err(format!("plugins/{folder} is not committed"));
        }
        let tree = String::from_utf8_lossy(&output.stdout).trim().to_string();
        trees.insert(id, tree);
    }
    Ok(trees)
}

/// The published targets of the repository in `dir`: path to entry.
fn published(dir: &Path) -> Result<BTreeMap<String, Value>, String> {
    let file: Value = serde_json::from_slice(&read(&dir.join("targets.json"))?)
        .map_err(|e| format!("targets.json: {e}"))?;
    let targets = file["signed"]["targets"].as_object();
    Ok(targets
        .map(|map| map.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default())
}

/// Adds the plugins `request` names whose version is new to the repository in `dir`, signs it
/// and writes the download service's catalog.
pub fn publish(
    dir: &Path,
    keys: RepositoryKeys,
    request: &Request,
    now: u64,
) -> Result<(), String> {
    let before = published(dir)?;
    let mut editor = RepositoryEditor::open(dir.to_path_buf(), keys, request.days * DAY_MS)
        .map_err(|e| e.to_string())?;
    let mut trees = BTreeMap::new();
    if !request.from.is_empty() {
        for source in &request.sources {
            trees.extend(source_trees(source)?);
        }
    }
    let bundles = request
        .from
        .iter()
        .map(|folder| Ok((folder, bundled(folder)?)))
        .collect::<Result<Vec<_>, String>>()?;
    let ids: BTreeSet<&String> = bundles.iter().flat_map(|(_, found)| found.keys()).collect();
    let (mut added, mut stale) = (Vec::new(), Vec::new());
    for id in ids {
        let folders = bundles
            .iter()
            .map(|(folder, found)| {
                found
                    .get(id)
                    .cloned()
                    .ok_or_else(|| format!("{} lacks {id}", folder.display()))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let tree = trees
            .get(id)
            .ok_or_else(|| format!("no --source has the plugin {id}"))?;
        let Packed {
            manifest,
            bytes,
            texts: own,
        } = package(&folders).map_err(|e| format!("{id}: {e}"))?;
        let version = manifest.plugin.version.clone();
        let known = before.values().find(|target| {
            let plugin = &target["custom"]["manifest"]["plugin"];
            plugin["id"] == id.as_str() && plugin["version"] == version.to_string()
        });
        if let Some(known) = known {
            if known["custom"]["source"].as_str() != Some(tree) {
                stale.push(format!("{id} {version}"));
            }
            continue;
        }
        // With its hash: what an interrupted run uploaded is not in the way of the next one.
        let name = format!(
            "{version}-{}.dfp",
            &format!("{:x}", Sha256::digest(&bytes))[..12]
        );
        let texts = texts_of(&manifest, &own, &request.texts)?;
        let path = editor
            .add_package(&name, &bytes, manifest, &texts)
            .map_err(|e| e.to_string())?;
        editor
            .describe(&path, "source", json!(tree))
            .map_err(|e| e.to_string())?;
        println!("added {path} ({} bytes)", bytes.len());
        added.push(path);
    }
    if !stale.is_empty() {
        return Err(format!(
            "changed since they were published; raise their version: {}",
            stale.join(", ")
        ));
    }
    editor.publish(now).map_err(|e| e.to_string())?;
    let catalog = catalog(&published(dir)?, dir, request)?;
    write(&request.catalog, &catalog.to_string())?;
    let lines: String = added
        .iter()
        .map(|path| format!("targets/{path}\n"))
        .collect();
    write(&dir.join("added.txt"), &lines)?;
    println!(
        "{} added; signed {} until {} days from now",
        added.len(),
        dir.display(),
        request.days
    );
    Ok(())
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// The catalog the download service imports: every version, from the source of its edition.
fn catalog(
    targets: &BTreeMap<String, Value>,
    dir: &Path,
    request: &Request,
) -> Result<Value, String> {
    let revoked = match fs::read(dir.join("targets/revocations.json")) {
        Ok(bytes) => devforge_plugin_sign::Revocations::parse(&bytes).map_err(|e| e.to_string())?,
        Err(_) => devforge_plugin_sign::Revocations::default(),
    };
    let mut plugins = Vec::new();
    for (path, target) in targets {
        let Some(manifest) = target["custom"].get("manifest") else {
            continue;
        };
        let manifest: Manifest =
            serde_json::from_value(manifest.clone()).map_err(|e| format!("{path}: {e}"))?;
        let (id, version) = (manifest.id().as_str(), manifest.plugin.version.to_string());
        let source = match manifest.plugin.edition {
            Edition::Community => "community",
            Edition::Ultimate => "ultimate",
        };
        let status = if revoked.plugin(id, &version).is_some() {
            "revoked"
        } else {
            "active"
        };
        plugins.push(json!({
            "id": id, "version": version, "status": status,
            "sha256": target["hashes"]["sha256"], "size": target["length"],
            "sources": { source: format!("targets/{path}") },
        }));
    }
    Ok(json!({
        "schemaVersion": 2, "app": APP, "sourceCommit": request.commit,
        "generation": request.generation, "plugins": plugins,
    }))
}

#[cfg(test)]
#[path = "plugin_repo_test.rs"]
mod tests;
