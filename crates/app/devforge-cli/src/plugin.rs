//! `devforge-cli plugin …`: tools for plugin authors.
//!
//! - `new` writes a minimal plugin directory;
//! - `pack` turns a plugin directory into a `.dfp` package;
//! - `keygen` creates an Ed25519 signing key;
//! - `sign` adds the author signature, or with `--marketplace` the countersignature;
//! - `verify` checks a package's contents and signatures and reports how far it is trusted.

use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

use clap::ValueEnum;
use devforge_base::{Error, PluginId, Result};
use devforge_plugin_manager::{
    AUTHOR_SIGNATURE, DIGESTS_FILE, MARKETPLACE_SIGNATURE, PackageBuilder, PackageLimits,
};
use devforge_plugin_sign::{
    KeyPair, PublicKey, TrustLevel, TrustStore, countersign, sign_author, verify_package,
};
use serde::Serialize;

fn io_error(path: &Path, error: &std::io::Error) -> Error {
    Error::new("cli.io")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

/// The runtime a new plugin starts with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum NewRuntime {
    /// No code: contributions are declared in the manifest only.
    None,
    Wasm,
    Process,
}

/// The files of a process plugin's own code, under `backend/`: a crate whose executable the
/// IDE runs, taking several calls at a time.
const PROCESS_TEMPLATE: [(&str, &str); 4] = [
    (
        "Cargo.toml",
        include_str!("../templates/process/Cargo.toml.template"),
    ),
    (
        "src/main.rs",
        include_str!("../templates/process/src/main.rs"),
    ),
    (
        "src/lib.rs",
        include_str!("../templates/process/src/lib.rs"),
    ),
    (
        "src/lib_test.rs",
        include_str!("../templates/process/src/lib_test.rs"),
    ),
];

/// The folder of a process plugin's own code: built into the executable the manifest names,
/// never packed itself.
const BACKEND_DIR: &str = "backend";

/// Writes a new plugin into `dir`, which must not exist yet. Returns the files written. A
/// process plugin gets its code in `backend/`, served by the process SDK several calls at a
/// time.
pub fn new_plugin(dir: &Path, id: &str, runtime: NewRuntime) -> Result<Vec<PathBuf>> {
    let id = PluginId::parse(id)?;
    if dir.exists() {
        return Err(Error::new("cli.plugin.exists").with("path", dir.display().to_string()));
    }
    let short = id.as_str().rsplit('.').next().unwrap_or(id.as_str());
    let name_key = format!("plugin.{short}.name");
    let entry = match runtime {
        NewRuntime::None => String::new(),
        NewRuntime::Wasm => "runtime = \"wasm\"\nentry = \"plugin.wasm\"\n".to_string(),
        NewRuntime::Process => format!("runtime = \"process\"\nentry = \"bin/{short}\"\n"),
    };
    let platform = env!("CARGO_PKG_VERSION")
        .rsplit_once('.')
        .map_or("0.1", |(major_minor, _)| major_minor);
    let manifest = format!(
        "schema = 1\n\n[plugin]\nid = \"{id}\"\nname = \"{name_key}\"\nversion = \"0.1.0\"\n{entry}\n[compatibility]\nplatform = \"^{platform}\"\n"
    );
    let locale = serde_json::to_string_pretty(&serde_json::json!({ name_key: short }))
        .map_err(|e| Error::new("cli.output.serialize-failed").with("reason", e.to_string()))?;
    let mut files = vec![
        (dir.join("plugin.toml"), manifest),
        (dir.join("locales").join("en.json"), locale + "\n"),
    ];
    if runtime == NewRuntime::Process {
        let backend = dir.join(BACKEND_DIR);
        files.extend(
            PROCESS_TEMPLATE
                .iter()
                .map(|(path, text)| (backend.join(path), text.replace("{short}", short))),
        );
    }
    for (path, text) in &files {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| io_error(parent, &e))?;
        }
        fs::write(path, text).map_err(|e| io_error(path, &e))?;
    }
    Ok(files.into_iter().map(|(path, _)| path).collect())
}

/// Every file under `dir` as a package path. Hidden entries, the plugin's own code
/// (`backend/`) and the digest list and signatures of an earlier package are left out; symbolic
/// links are refused.
fn collect(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>) -> Result<()> {
    let listing = fs::read_dir(dir).map_err(|e| io_error(dir, &e))?;
    let mut entries: Vec<_> = listing.flatten().collect();
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || (prefix.is_empty() && name == BACKEND_DIR) {
            continue;
        }
        let path = entry.path();
        let package_path = format!("{prefix}{name}");
        let kind = entry.file_type().map_err(|e| io_error(&path, &e))?;
        if kind.is_symlink() {
            return Err(Error::new("plugin.package.symlink").with("path", package_path));
        }
        if kind.is_dir() {
            collect(&path, &format!("{package_path}/"), out)?;
        } else if !matches!(
            package_path.as_str(),
            DIGESTS_FILE | AUTHOR_SIGNATURE | MARKETPLACE_SIGNATURE
        ) {
            out.push((package_path, path));
        }
    }
    Ok(())
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).is_ok_and(|meta| meta.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(_path: &Path) -> bool {
    false
}

/// Writes `builder` to `path` through a temporary file, so a failure leaves no half package.
fn write_package(builder: &PackageBuilder, path: &Path) -> Result<()> {
    let temp = path.with_extension("dfp.tmp");
    let file = File::create(&temp).map_err(|e| io_error(&temp, &e))?;
    let written = builder
        .write(BufWriter::new(file))
        .and_then(|mut writer| writer.flush().map_err(|e| io_error(&temp, &e)));
    if let Err(error) = written {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    fs::rename(&temp, path).map_err(|e| io_error(path, &e))
}

/// Packs the plugin in `dir`. The output defaults to `<id>-<version>.dfp` next to `dir`.
pub fn pack(dir: &Path, output: Option<&Path>) -> Result<PathBuf> {
    let mut files = Vec::new();
    collect(dir, "", &mut files)?;
    let mut builder = PackageBuilder::new();
    for (package_path, path) in files {
        let bytes = fs::read(&path).map_err(|e| io_error(&path, &e))?;
        if is_executable(&path) {
            builder.executable(&package_path, bytes)?;
        } else {
            builder.file(&package_path, bytes)?;
        }
    }
    let manifest = builder.manifest()?;
    let output = output.map_or_else(
        || {
            let name = format!("{}-{}.dfp", manifest.id(), manifest.plugin.version);
            dir.parent().unwrap_or(Path::new(".")).join(name)
        },
        Path::to_path_buf,
    );
    write_package(&builder, &output)?;
    Ok(output)
}

/// Writes a new secret key to `output` (readable by the owner only) and its public key to
/// `<output>.pub`. Existing files are never overwritten.
pub fn keygen(output: &Path) -> Result<PublicKey> {
    let key = KeyPair::generate()?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(output).map_err(|e| io_error(output, &e))?;
    file.write_all(format!("{}\n", key.to_secret_hex()).as_bytes())
        .map_err(|e| io_error(output, &e))?;
    let public = key.public();
    let public_path = PathBuf::from(format!("{}.pub", output.display()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&public_path)
        .map_err(|e| io_error(&public_path, &e))?;
    file.write_all(format!("{public}\n").as_bytes())
        .map_err(|e| io_error(&public_path, &e))?;
    Ok(public)
}

fn read_package(package: &Path) -> Result<PackageBuilder> {
    let file = File::open(package).map_err(|e| io_error(package, &e))?;
    PackageBuilder::read(BufReader::new(file), &PackageLimits::default())
}

/// Signs `package` in place with the key in `key_file`: the author signature (dropping a
/// countersignature made for an earlier one), or with `marketplace` the countersignature.
pub fn sign(package: &Path, key_file: &Path, marketplace: bool) -> Result<PublicKey> {
    let secret = fs::read_to_string(key_file).map_err(|e| io_error(key_file, &e))?;
    let key = KeyPair::from_secret_hex(&secret)?;
    let mut builder = read_package(package)?;
    builder.manifest()?;
    let digests = builder.digests();
    if marketplace {
        let author = builder
            .get(AUTHOR_SIGNATURE)
            .ok_or_else(|| Error::new("plugin.sign.author-missing"))?;
        let signature = countersign(&key, digests.as_bytes(), author)?;
        builder.file(MARKETPLACE_SIGNATURE, signature)?;
    } else {
        let signature = sign_author(&key, digests.as_bytes());
        builder
            .remove(MARKETPLACE_SIGNATURE)
            .file(AUTHOR_SIGNATURE, signature)?;
    }
    write_package(&builder, package)?;
    Ok(key.public())
}

/// What `verify` found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyReport {
    pub id: String,
    pub version: String,
    pub files: usize,
    pub level: &'static str,
    pub author: Option<String>,
    pub marketplace: Option<String>,
}

impl VerifyReport {
    pub fn render_text(&self) -> String {
        let mut text = format!(
            "{} {}: {} files, {}",
            self.id, self.version, self.files, self.level
        );
        if let Some(author) = &self.author {
            text.push_str(&format!("\n  author key: {author}"));
        }
        if let Some(marketplace) = &self.marketplace {
            text.push_str(&format!("\n  marketplace key: {marketplace}"));
        }
        text
    }
}

/// The trust level `verify --require` asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum RequiredTrust {
    Unsigned,
    SelfSigned,
    TrustedAuthor,
    Marketplace,
}

impl From<RequiredTrust> for TrustLevel {
    fn from(value: RequiredTrust) -> Self {
        match value {
            RequiredTrust::Unsigned => Self::Unsigned,
            RequiredTrust::SelfSigned => Self::SelfSigned,
            RequiredTrust::TrustedAuthor => Self::TrustedAuthor,
            RequiredTrust::Marketplace => Self::Marketplace,
        }
    }
}

/// Checks the contents and signatures of `package`. Keys are given as public key hex.
pub fn verify(
    package: &Path,
    marketplaces: &[String],
    authors: &[String],
    require: Option<RequiredTrust>,
) -> Result<VerifyReport> {
    let mut trust = TrustStore::new();
    for key in marketplaces {
        trust.trust_marketplace(&PublicKey::from_hex(key)?);
    }
    for key in authors {
        trust.trust_author(&PublicKey::from_hex(key)?);
    }
    let builder = read_package(package)?;
    let manifest = builder.manifest()?;
    let verified = verify_package(
        builder.digests().as_bytes(),
        builder.get(AUTHOR_SIGNATURE),
        builder.get(MARKETPLACE_SIGNATURE),
        &trust,
    )?;
    if let Some(required) = require {
        verified.require(required.into())?;
    }
    Ok(VerifyReport {
        id: manifest.id().to_string(),
        version: manifest.plugin.version.to_string(),
        files: builder.paths().count(),
        level: verified.level.name(),
        author: verified.author.map(|key| key.to_hex()),
        marketplace: verified.marketplace.map(|key| key.to_hex()),
    })
}

#[cfg(test)]
#[path = "plugin_test.rs"]
mod tests;
