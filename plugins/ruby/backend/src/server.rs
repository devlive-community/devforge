//! ruby-lsp, for a computer without a Ruby language server: a gem, which the project's own Ruby
//! installs into the plugin's data folder, apart from the user's gems.

use std::path::{Path, PathBuf};
use std::process::Command;

use devforge_base::{Error, Result};
use devforge_native::sdk;
use devforge_process_sdk::{Component, Host};
use serde_json::{Value, json};

pub const NAME: &str = "ruby-lsp";
const VERSION: &str = "0.26.11";
/// The oldest Ruby that runs it.
const RUBY: u32 = 3;

/// Which gems the Ruby at `program` can load (`3.4.0`); none for one too old for the server.
fn series(program: &Path) -> Option<String> {
    let series = sdk::ask(program, &["-e", "print RbConfig::CONFIG['ruby_version']"])?;
    let major: u32 = series.split('.').next()?.parse().ok()?;
    (major >= RUBY).then_some(series)
}

/// Where the gems for the Ruby at `program` go below `data`; none when it is too old.
pub fn folder(data: &Path, program: &Path) -> Option<PathBuf> {
    Some(data.join(NAME).join(VERSION).join(series(program)?))
}

/// The server installed for any Ruby.
pub fn any(data: &Path) -> Option<PathBuf> {
    let series = std::fs::read_dir(data.join(NAME).join(VERSION)).ok()?;
    let mut scripts = series
        .flatten()
        .map(|one| one.path().join("bin").join(NAME));
    scripts.find(|script| script.is_file())
}

/// How the server installed in `folder` is started; none when it is not there.
pub fn launch(folder: &Path, program: &Path) -> Option<Value> {
    let script = folder.join("bin").join(NAME);
    script
        .is_file()
        .then(|| json!({ "command": program, "args": [script], "env": { "GEM_PATH": folder } }))
}

/// Asks the user, then has the Ruby at `program` install the server into `folder`.
pub fn install(host: &Host, folder: &Path, program: &Path, wanted: bool) -> Result<()> {
    let component = Component {
        name: NAME.into(),
        version: Some(VERSION.into()),
        license: Some("MIT".into()),
        why: Some("download.server".into()),
        urls: vec![format!("https://rubygems.org/gems/{NAME}-{VERSION}.gem")],
        setting: Some(crate::OWN_SERVER.into()),
        wanted,
        ..Component::default()
    };
    devforge_fetched::allowed(host, component)?;
    let task = host.start_retryable_task(NAME, "task.prepare", json!({ "name": NAME }), false)?;
    let mut command = Command::new(program);
    command
        .args(["-S", "gem", "install", NAME, "--version", VERSION])
        .args(["--no-document", "--install-dir"])
        .arg(folder)
        .current_dir(std::env::temp_dir());
    let failed = |reason: String| Error::new("ruby.server-install").with("reason", reason);
    let installed = match task.run(&mut command, |_| {}) {
        Ok(ran) if ran.status.success() => Ok(()),
        Ok(ran) => Err(failed(ran.status.to_string())),
        Err(error) => Err(failed(error.to_string())),
    };
    let _ = match &installed {
        Ok(()) => task.succeed(),
        Err(error) => task.fail(error),
    };
    installed
}
