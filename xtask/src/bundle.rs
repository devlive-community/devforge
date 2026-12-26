//! `cargo xtask bundle-plugins [--release] [--from <repository>] [--base | --all]`: assembles the packages of the
//! plugins the desktop application ships with (crates/app/devforge-desktop/bundled-plugins.toml)
//! into `target/bundled-plugins/<plugin id>/`.
//!
//! With `--from`, the plugins are those of another repository built on this one (its
//! `plugins/` folders listed in its own `bundled-plugins.toml`, their code built in its own
//! cargo workspace), assembled into its `target/bundled-plugins/`.
//!
//! An application that knows a marketplace ships with the list's `base` only: with `--base`, or
//! with `--release` when `DEVFORGE_MARKETPLACE_URL` and `DEVFORGE_MARKETPLACE_ROOT` are set as
//! they are for its build (`--all` bundles everything still). The other plugins of the list are
//! named in `moved*.json` next to the packages, for the application to download those its user
//! had with an earlier version.
//!
//! A plugin's package is its folder without its development files (see [`DEVELOPMENT`]) and
//! without the cargo packages it holds (the crates its code is built from). A
//! plugin with code of its own in `backend/` (a cargo package of the workspace) gets it
//! compiled to the `entry` its manifest names, with `{target}` and `{exe}` filled in for
//! this machine, or for the one Tauri names in `TAURI_ENV_TARGET_TRIPLE` when it packs an
//! application for another (an Intel Mac's, on Apple silicon). A plugin with Java code gets each `jvm/<name>/` compiled into `lib/<name>.jar`
//! (see [`build_jvm`]). Nothing here knows any plugin by name.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::shell::{repo_root, run, run_in};

/// Where the packages are assembled, relative to the repository.
pub const OUTPUT: &str = "target/bundled-plugins";
/// The list of shipped plugins, relative to the repository.
const LIST: &str = "crates/app/devforge-desktop/bundled-plugins.toml";
/// Files and folders of a plugin's folder that are for building it, not part of its package.
pub const DEVELOPMENT: &[&str] = &[
    "backend",
    "jvm",
    "node_modules",
    "scripts",
    "test",
    "package.json",
    "tsconfig.json",
    ".gitignore",
];

/// What `bundle-plugins` is asked: whether to build for release, and the repository whose
/// plugins to bundle when not this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub release: bool,
    pub from: Option<PathBuf>,
    /// Whether only the base plugins are bundled; `None` when it was not said.
    pub base: Option<bool>,
}

/// The options of `args`.
pub fn parse_options(args: &[String]) -> Result<Options, String> {
    const USAGE: &str =
        "usage: cargo xtask bundle-plugins [--release] [--from <repository>] [--base | --all]";
    let mut options = Options {
        release: false,
        from: None,
        base: None,
    };
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--release" if !options.release => options.release = true,
            "--from" if options.from.is_none() => {
                options.from = Some(PathBuf::from(rest.next().ok_or(USAGE)?));
            }
            "--base" | "--all" if options.base.is_none() => options.base = Some(arg == "--base"),
            _ => return Err(USAGE.into()),
        }
    }
    Ok(options)
}

/// Whether to bundle the base plugins only, when `asked` does not say: for a release that knows
/// a marketplace, by what `variable` gives for the names of the environment.
pub fn base_only(options: &Options, variable: impl Fn(&str) -> Option<String>) -> bool {
    let set = |name: &str| variable(name).is_some_and(|value| !value.trim().is_empty());
    options.base.unwrap_or_else(|| {
        options.release && set("DEVFORGE_MARKETPLACE_URL") && set("DEVFORGE_MARKETPLACE_ROOT")
    })
}

pub fn run_command(args: &[String]) -> Result<(), String> {
    let options = parse_options(args)?;
    let base = base_only(&options, |name| std::env::var(name).ok());
    let Options { release, from, .. } = options;
    let moved_name = match from {
        Some(_) => "moved-more.json",
        None => "moved.json",
    };
    let (root, list) = match from {
        Some(from) => {
            // Not canonicalize: on Windows its `\\?\` paths are none that javac reads.
            let from = std::path::absolute(&from)
                .map_err(|e| format!("cannot find {}: {e}", from.display()))?;
            let list = from.join("bundled-plugins.toml");
            (from, list)
        }
        None => (repo_root(), repo_root().join(LIST)),
    };
    let List {
        plugins,
        base: kept,
    } = read_list(&list)?;
    let (list, moved): (Vec<String>, Vec<String>) = plugins
        .into_iter()
        .partition(|folder| !base || kept.contains(folder));
    let output = root.join(OUTPUT);
    if output.exists() {
        fs::remove_dir_all(&output)
            .map_err(|e| format!("cannot clear {}: {e}", output.display()))?;
    }
    if !moved.is_empty() {
        let ids = moved
            .iter()
            .map(|folder| Ok(read_manifest(&root.join("plugins").join(folder))?.id))
            .collect::<Result<Vec<String>, String>>()?;
        fs::create_dir_all(&output)
            .map_err(|e| format!("cannot create {}: {e}", output.display()))?;
        let text = serde_json::to_string(&ids).map_err(|e| e.to_string())?;
        fs::write(output.join(moved_name), text)
            .map_err(|e| format!("cannot write {moved_name}: {e}"))?;
        println!("left to the marketplace: {}", moved.join(", "));
    }
    let mut java = Vec::new();
    for folder in list {
        let source = root.join("plugins").join(&folder);
        let manifest = read_manifest(&source)?;
        let target = output.join(&manifest.id);
        copy_package(&source, &target)?;
        if source.join("backend/Cargo.toml").is_file() {
            build_backend(&root, &source, &manifest, &target, release)?;
        }
        if source.join("jvm").is_dir() {
            java.push((jvm_specs(&source)?, source, manifest, target));
        }
        println!("bundled {folder}");
    }
    // Java code compiled against another plugin's jars waits for that plugin's.
    let ids: Vec<String> = java.iter().map(|(_, _, m, _)| m.id.clone()).collect();
    let order = jvm_order(
        &java
            .iter()
            .map(|(specs, _, m, _)| (m.id.clone(), provided_plugins(specs)))
            .collect::<Vec<_>>(),
    )?;
    for id in order {
        let index = ids.iter().position(|i| *i == id).unwrap_or_default();
        let (specs, _, manifest, target) = &java[index];
        build_jvm(&root, &output, specs, manifest, target)?;
    }
    Ok(())
}

/// The jar `name` of the bundled plugin `plugin`: from this run's `output`, else, for plugins of
/// another repository (`--from`), from this repository's bundled plugins, built before.
pub fn provided_jar(output: &Path, own: &Path, plugin: &str, name: &str) -> Option<PathBuf> {
    [output, own]
        .iter()
        .map(|folder| folder.join(plugin).join("lib").join(format!("{name}.jar")))
        .find(|path| path.is_file())
}

/// The plugins (ids) whose jars `specs` are compiled against.
fn provided_plugins(specs: &[(String, PathBuf, JarSpec)]) -> Vec<String> {
    let mut ids: Vec<String> = specs
        .iter()
        .flat_map(|(_, _, spec)| spec.provided.iter())
        .filter_map(|jar| jar.split_once(':').map(|(id, _)| id.to_string()))
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

/// The plugins of `needs` (id, ids whose jars it needs) in an order where each comes after
/// those it needs among them.
pub fn jvm_order(needs: &[(String, Vec<String>)]) -> Result<Vec<String>, String> {
    let known: Vec<&String> = needs.iter().map(|(id, _)| id).collect();
    let mut done: Vec<String> = Vec::new();
    while done.len() < needs.len() {
        let next = needs.iter().find(|(id, wants)| {
            !done.contains(id)
                && wants
                    .iter()
                    .all(|want| want == id || done.contains(want) || !known.contains(&want))
        });
        match next {
            Some((id, _)) => done.push(id.clone()),
            None => {
                return Err("plugins' Java code needs each other's jars in a cycle".into());
            }
        }
    }
    Ok(done)
}

/// A `bundled-plugins.toml`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct List {
    pub plugins: Vec<String>,
    /// Those of `plugins` an application that knows a marketplace ships with.
    #[serde(default)]
    pub base: Vec<String>,
}

pub fn read_list(path: &Path) -> Result<List, String> {
    let text =
        fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let list: List = toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    match list.base.iter().find(|name| !list.plugins.contains(name)) {
        Some(name) => Err(format!(
            "{}: base names {name}, plugins does not",
            path.display()
        )),
        None => Ok(list),
    }
}

/// What bundling needs of a plugin's manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageManifest {
    pub id: String,
    pub entry: Option<String>,
}

fn read_manifest(folder: &Path) -> Result<PackageManifest, String> {
    let path = folder.join("plugin.toml");
    let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    refuse_invalid(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    parse_manifest(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// The first reason the IDE would not load a plugin with the manifest `text`, as an error.
pub fn refuse_invalid(text: &str) -> Result<(), String> {
    use devforge_plugin_manifest::{Manifest, Severity, validate};
    let manifest = Manifest::parse(text).map_err(|e| e.to_string())?;
    match validate(&manifest)
        .into_iter()
        .find(|d| d.severity == Severity::Error)
    {
        Some(found) => Err(found.problem.to_string()),
        None => Ok(()),
    }
}

pub fn parse_manifest(text: &str) -> Result<PackageManifest, String> {
    let value: toml::Value = toml::from_str(text).map_err(|e| e.to_string())?;
    let plugin = value.get("plugin").ok_or("no [plugin] table")?;
    let id = plugin
        .get("id")
        .and_then(toml::Value::as_str)
        .ok_or("no plugin.id")?
        .to_string();
    let entry = plugin
        .get("entry")
        .and_then(toml::Value::as_str)
        .map(ToString::to_string);
    Ok(PackageManifest { id, entry })
}

/// Copies `source` to `target`, leaving out development files at its top.
fn copy_package(source: &Path, target: &Path) -> Result<(), String> {
    fs::create_dir_all(target).map_err(|e| format!("cannot create {}: {e}", target.display()))?;
    let entries =
        fs::read_dir(source).map_err(|e| format!("cannot read {}: {e}", source.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        if is_development(&entry.path()) {
            continue;
        }
        copy_tree(&entry.path(), &target.join(&name))?;
    }
    Ok(())
}

/// Whether the file or folder at `path`, directly in a plugin's folder, is for building the
/// plugin: a name of [`DEVELOPMENT`], or a cargo package.
pub fn is_development(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    DEVELOPMENT.contains(&name.as_ref()) || path.join("Cargo.toml").is_file()
}

pub fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    if from.is_dir() {
        fs::create_dir_all(to).map_err(|e| format!("cannot create {}: {e}", to.display()))?;
        let entries =
            fs::read_dir(from).map_err(|e| format!("cannot read {}: {e}", from.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| e.to_string())?;
            copy_tree(&entry.path(), &to.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        fs::copy(from, to)
            .map(drop)
            .map_err(|e| format!("cannot copy {}: {e}", from.display()))
    }
}

/// The triple this machine builds for.
pub fn host_triple() -> Result<String, String> {
    let output = Command::new("rustc")
        .arg("-vV")
        .output()
        .map_err(|e| format!("cannot run rustc: {e}"))?;
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("host: ").map(ToString::to_string))
        .ok_or_else(|| "rustc did not name its host".into())
}

/// What Tauri asks to build for, when that is not this machine (`host`).
pub fn other_target(asked: Option<String>, host: &str) -> Option<String> {
    asked.filter(|triple| !triple.is_empty() && triple != host)
}

/// What the programs built for `triple` end in.
pub fn exe_suffix(triple: &str) -> &'static str {
    if triple.contains("-windows-") {
        ".exe"
    } else {
        ""
    }
}

/// `entry` with `{target}` and `{exe}` filled in.
pub fn resolve_entry(entry: &str, triple: &str, exe: &str) -> String {
    entry.replace("{target}", triple).replace("{exe}", exe)
}

fn cargo_package_name(backend: &Path) -> Result<String, String> {
    let path = backend.join("Cargo.toml");
    let text =
        fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let value: toml::Value =
        toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    value
        .get("package")
        .and_then(|p| p.get("name"))
        .and_then(toml::Value::as_str)
        .map(ToString::to_string)
        .ok_or_else(|| format!("{}: no package.name", path.display()))
}

/// Builds the plugin's `backend/` and puts the executable at the manifest's `entry`.
fn build_backend(
    root: &Path,
    source: &Path,
    manifest: &PackageManifest,
    target: &Path,
    release: bool,
) -> Result<(), String> {
    let entry = manifest
        .entry
        .as_deref()
        .ok_or_else(|| format!("{}: backend/ but no plugin.entry", manifest.id))?;
    let package = cargo_package_name(&source.join("backend"))?;
    let mut args = vec!["build", "--quiet", "-p", package.as_str()];
    if release {
        args.push("--release");
    }
    let host = host_triple()?;
    let other = other_target(std::env::var("TAURI_ENV_TARGET_TRIPLE").ok(), &host);
    let mut folder = root.join("target");
    if let Some(triple) = &other {
        args.extend(["--target", triple.as_str()]);
        folder.push(triple);
    }
    run_in(root, "cargo", &args)?;
    let triple = other.unwrap_or(host);
    let resolved = resolve_entry(entry, &triple, exe_suffix(&triple));
    let built_name = Path::new(&resolved)
        .file_name()
        .ok_or_else(|| format!("{}: entry {entry} names no file", manifest.id))?;
    let built: PathBuf = folder
        .join(if release { "release" } else { "debug" })
        .join(built_name);
    let destination = target.join(&resolved);
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    fs::copy(&built, &destination)
        .map(drop)
        .map_err(|e| format!("cannot copy {}: {e}", built.display()))
}

/// How a jar of a plugin's `jvm/<name>/jar.toml` is built.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JarSpec {
    /// The Java version it is compiled for (`javac --release`).
    pub release: u32,
    /// The class its manifest names to run (`java -jar`).
    #[serde(default)]
    pub main: Option<String>,
    /// Jars from Maven Central it is compiled against and that ship next to it in `lib/`,
    /// unless a library says `ship = false` (an API whose jar the program finds where it runs).
    #[serde(default)]
    pub libraries: Vec<Library>,
    /// Jars of other plugins (`<plugin id>:<jar name>`, from the plugin's `lib/`) it is
    /// compiled against but that do not ship with it: the API of the plugin that runs it.
    #[serde(default)]
    pub provided: Vec<String>,
}

/// A jar from Maven Central, or another Maven repository it names, pinned by its checksum.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Library {
    /// `group:artifact:version`.
    pub coordinates: String,
    /// The jar's SHA-256, in hex.
    pub sha256: String,
    /// Whether it ships in the package; when not, it is only compiled against.
    #[serde(default = "shipped")]
    pub ship: bool,
    /// The `https://` Maven repository it comes from, for a project that does not publish to
    /// Maven Central; Central otherwise.
    #[serde(default)]
    pub repository: Option<String>,
}

fn shipped() -> bool {
    true
}

/// Where Maven Central keeps jars.
const MAVEN_CENTRAL: &str = "https://repo.maven.apache.org/maven2";

impl Library {
    /// `(group, artifact, version)`, each a plain name.
    pub fn parts(&self) -> Result<(&str, &str, &str), String> {
        let parts: Vec<&str> = self.coordinates.split(':').collect();
        let plain = |part: &str| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
                && !part.contains("..")
        };
        match parts[..] {
            [group, artifact, version] if [group, artifact, version].into_iter().all(plain) => {
                Ok((group, artifact, version))
            }
            _ => Err(format!(
                "library `{}` is not group:artifact:version",
                self.coordinates
            )),
        }
    }

    /// `<artifact>-<version>.jar`, its name in `lib/`.
    pub fn file_name(&self) -> Result<String, String> {
        let (_, artifact, version) = self.parts()?;
        Ok(format!("{artifact}-{version}.jar"))
    }

    pub fn url(&self) -> Result<String, String> {
        let (group, artifact, version) = self.parts()?;
        let base = match &self.repository {
            Some(repository) => {
                let plain = repository.starts_with("https://")
                    && !repository.contains(char::is_whitespace)
                    && !repository.contains("..");
                if !plain {
                    return Err(format!(
                        "library `{}`: repository `{repository}` is not an https:// URL",
                        self.coordinates
                    ));
                }
                repository.trim_end_matches('/')
            }
            None => MAVEN_CENTRAL,
        };
        Ok(format!(
            "{base}/{}/{artifact}/{version}/{}",
            group.replace('.', "/"),
            self.file_name()?
        ))
    }
}

pub fn parse_jar_spec(text: &str) -> Result<JarSpec, String> {
    let spec: JarSpec = toml::from_str(text).map_err(|e| e.to_string())?;
    for jar in &spec.provided {
        let plain = |part: &str| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
                && !part.contains("..")
        };
        if !jar
            .split_once(':')
            .is_some_and(|(id, name)| plain(id) && plain(name))
        {
            return Err(format!(
                "provided jar `{jar}` is not <plugin id>:<jar name>"
            ));
        }
    }
    for library in &spec.libraries {
        library.url()?;
        if library.sha256.len() != 64 || !library.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(format!(
                "library `{}` needs its sha256 in hex",
                library.coordinates
            ));
        }
    }
    Ok(spec)
}

fn sha256_of(path: &Path) -> Result<String, String> {
    use sha2::Digest;
    let bytes = fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    Ok(sha2::Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// The library's jar in the cache under `target/jvm-libraries`, downloaded with `curl` when
/// it is not there yet. Fails when its checksum is not the pinned one.
fn fetch_library(root: &Path, library: &Library) -> Result<PathBuf, String> {
    let (group, _, _) = library.parts()?;
    let cached = root
        .join("target/jvm-libraries")
        .join(group)
        .join(library.file_name()?);
    if cached.is_file() && sha256_of(&cached)?.eq_ignore_ascii_case(&library.sha256) {
        return Ok(cached);
    }
    if let Some(parent) = cached.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    let partial = cached.with_extension("part");
    let url = library.url()?;
    let partial_name = partial.display().to_string();
    run(
        "curl",
        &["-fsSL", "--retry", "3", "-o", &partial_name, &url],
    )
    .map_err(|e| format!("{e} (downloading {})", library.coordinates))?;
    let found = sha256_of(&partial)?;
    if !found.eq_ignore_ascii_case(&library.sha256) {
        let _ = fs::remove_file(&partial);
        return Err(format!(
            "{} has sha256 {found}, not the pinned {}",
            library.coordinates, library.sha256
        ));
    }
    fs::rename(&partial, &cached).map_err(|e| format!("cannot move {}: {e}", partial.display()))?;
    Ok(cached)
}

/// A JDK tool (`javac`, `jar`): from `JAVA_HOME` when it is set, else the `PATH`'s.
pub fn jdk_tool(name: &str, java_home: Option<&Path>) -> PathBuf {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    match java_home {
        Some(home) => home.join("bin").join(file),
        None => PathBuf::from(file),
    }
}

/// Every file under `dir`, sorted.
fn files_under(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        let entries =
            fs::read_dir(&next).map_err(|e| format!("cannot read {}: {e}", next.display()))?;
        for entry in entries {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                out.push(path);
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Each `jvm/<name>/` of the plugin with Java sources (`src/`): its name, folder and
/// [`JarSpec`], by name.
fn jvm_specs(source: &Path) -> Result<Vec<(String, PathBuf, JarSpec)>, String> {
    let mut folders: Vec<PathBuf> = fs::read_dir(source.join("jvm"))
        .map_err(|e| format!("cannot read {}/jvm: {e}", source.display()))?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.join("src").is_dir())
        .collect();
    folders.sort();
    folders
        .into_iter()
        .map(|folder| {
            let name = folder
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let spec_path = folder.join("jar.toml");
            let spec_text = fs::read_to_string(&spec_path)
                .map_err(|e| format!("cannot read {}: {e}", spec_path.display()))?;
            let spec =
                parse_jar_spec(&spec_text).map_err(|e| format!("{}: {e}", spec_path.display()))?;
            Ok((name, folder, spec))
        })
        .collect()
}

/// Compiles each `jvm/<name>/` of the plugin (by name: `src/` holds the Java sources and
/// resources such as `META-INF/services`, `jar.toml` the [`JarSpec`]) into `lib/<name>.jar` of
/// its package, with the jars built before it, its libraries and the other plugins' jars it is
/// provided on the class path; the libraries ship in `lib/` too. Needs a JDK, and `curl` for
/// libraries not cached yet.
fn build_jvm(
    root: &Path,
    output: &Path,
    specs: &[(String, PathBuf, JarSpec)],
    manifest: &PackageManifest,
    target: &Path,
) -> Result<(), String> {
    let java_home = std::env::var_os("JAVA_HOME").map(PathBuf::from);
    let javac = jdk_tool("javac", java_home.as_deref());
    let jar = jdk_tool("jar", java_home.as_deref());
    let lib = target.join("lib");
    fs::create_dir_all(&lib).map_err(|e| format!("cannot create {}: {e}", lib.display()))?;
    let mut built: Vec<PathBuf> = Vec::new();
    for (name, folder, spec) in specs {
        let classes = root
            .join("target/jvm-classes")
            .join(&manifest.id)
            .join(name);
        if classes.exists() {
            fs::remove_dir_all(&classes)
                .map_err(|e| format!("cannot clear {}: {e}", classes.display()))?;
        }
        fs::create_dir_all(&classes)
            .map_err(|e| format!("cannot create {}: {e}", classes.display()))?;
        let src = folder.join("src");
        let mut sources = Vec::new();
        for file in files_under(&src)? {
            if file.extension().is_some_and(|e| e == "java") {
                sources.push(file);
            } else {
                let relative = file.strip_prefix(&src).map_err(|e| e.to_string())?;
                let to = classes.join(relative);
                if let Some(parent) = to.parent() {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
                }
                fs::copy(&file, &to).map_err(|e| format!("cannot copy {}: {e}", file.display()))?;
            }
        }
        let list = classes.with_extension("sources");
        let listed: Vec<String> = sources
            .iter()
            .map(|p| format!("\"{}\"", p.display().to_string().replace('\\', "/")))
            .collect();
        fs::write(&list, listed.join("\n"))
            .map_err(|e| format!("cannot write {}: {e}", list.display()))?;
        let mut args: Vec<String> = vec![
            "--release".into(),
            spec.release.to_string(),
            "-encoding".into(),
            "UTF-8".into(),
            // Every warning but the one that an older release (Java 8, for programs running in
            // the user's JVM) will go away some day, and that a library's manifest names jars
            // that are not next to it.
            "-Xlint:all,-options,-path".into(),
            "-Werror".into(),
            "-d".into(),
            classes.display().to_string(),
        ];
        // Compiled against only, not shipped.
        let mut compile_only: Vec<PathBuf> = Vec::new();
        for library in &spec.libraries {
            let fetched = fetch_library(root, library)?;
            if !library.ship {
                compile_only.push(fetched);
                continue;
            }
            let shipped = lib.join(library.file_name()?);
            fs::copy(&fetched, &shipped)
                .map_err(|e| format!("cannot copy {}: {e}", fetched.display()))?;
            if !built.contains(&shipped) {
                built.push(shipped);
            }
        }
        let mut provided = Vec::new();
        for entry in &spec.provided {
            let (plugin, jar_name) = entry.split_once(':').unwrap_or_default();
            let Some(path) = provided_jar(output, &repo_root().join(OUTPUT), plugin, jar_name)
            else {
                return Err(format!(
                    "{name}.jar needs {entry}, but {} is not there (is the plugin bundled?)",
                    output.join(plugin).display()
                ));
            };
            provided.push(path);
        }
        if !built.is_empty() || !provided.is_empty() || !compile_only.is_empty() {
            let separator = if cfg!(windows) { ";" } else { ":" };
            let path: Vec<String> = built
                .iter()
                .chain(&provided)
                .chain(&compile_only)
                .map(|p| p.display().to_string())
                .collect();
            args.push("-cp".into());
            args.push(path.join(separator));
        }
        args.push(format!("@{}", list.display()));
        let javac_name = javac.display().to_string();
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        run(&javac_name, &refs).map_err(|e| format!("{e} (building {name}.jar needs a JDK)"))?;
        let out = lib.join(format!("{name}.jar"));
        let mut jar_args: Vec<String> = vec![
            "--create".into(),
            "--file".into(),
            out.display().to_string(),
        ];
        if let Some(main) = &spec.main {
            jar_args.push("--main-class".into());
            jar_args.push(main.clone());
        }
        jar_args.extend(["-C".into(), classes.display().to_string(), ".".into()]);
        let refs: Vec<&str> = jar_args.iter().map(String::as_str).collect();
        run(&jar.display().to_string(), &refs)?;
        built.push(out);
    }
    Ok(())
}

#[cfg(test)]
#[path = "bundle_test.rs"]
mod tests;
