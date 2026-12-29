//! The .NET SDKs of this computer, and the language server among its tools.

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_native::chosen;
use devforge_native::sdk::{self, Place, Sdk};

/// The kind of toolchain a .NET SDK is.
pub const KIND: &str = "dotnet";
pub const DOTNET: &str = "dotnet";
/// The language server, which `dotnet tool install --global` installs.
pub const SERVER: &str = "csharp-ls";

fn variable(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn home() -> Option<PathBuf> {
    variable(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
}

/// Every `dotnet` of this computer, the one used first.
pub fn all() -> Vec<(&'static str, PathBuf)> {
    let mut places = sdk::on_path();
    let mut add = |how, folder: PathBuf| places.push(Place { how, folder });
    if let Some(root) = variable("DOTNET_ROOT") {
        add("DOTNET_ROOT", root);
    }
    if let Some(home) = home() {
        add("dotnet-install", home.join(".dotnet"));
    }
    if let Some(programs) = variable("ProgramFiles") {
        add("Microsoft", programs.join("dotnet"));
    }
    if cfg!(unix) {
        for folder in [
            "/usr/local/share/dotnet",
            "/usr/share/dotnet",
            "/usr/lib/dotnet",
        ] {
            add("Microsoft", folder.into());
        }
        for folder in ["/opt/homebrew/bin", "/usr/local/bin"] {
            add("Homebrew", folder.into());
        }
    }
    sdk::programs_in(&[DOTNET], &places)
}

/// The versions of the SDKs of the `dotnet` at `program`, the newest last.
pub fn versions(program: &Path) -> Vec<String> {
    let said = sdk::ask(program, &["--list-sdks"]).unwrap_or_default();
    let versions = said.lines().filter_map(|line| line.split_once(" ["));
    versions.map(|(version, _)| version.to_string()).collect()
}

/// The newest SDK of the `dotnet` at `program`, and the folder everything of it is in.
pub fn newest(program: &Path) -> Option<(String, PathBuf)> {
    // `9.0.108 [/usr/share/dotnet/sdk]`, the newest last.
    let said = sdk::ask(program, &["--list-sdks"])?;
    let (version, folder) = said.lines().last()?.split_once(" [")?;
    let folder = Path::new(folder.trim_end().strip_suffix(']')?);
    Some((version.to_string(), folder.parent()?.to_path_buf()))
}

/// What the .NET at `program` is.
pub fn describe(program: &Path) -> Option<Sdk> {
    let (version, root) = newest(program)?;
    let info = sdk::ask(program, &["--info"])?;
    let rid = info
        .lines()
        .find_map(|line| line.trim().strip_prefix("RID:"));
    let arch = rid.and_then(|rid| rid.trim().rsplit('-').next());
    Some(Sdk {
        vendor: None,
        version: sdk::version(&version)?,
        arch: arch.unwrap_or(std::env::consts::ARCH).to_string(),
        home: root,
        programs: vec![(DOTNET, program.to_path_buf())],
    })
}

/// The `dotnet` to use: `own` where the user chose one, else the first of this computer.
pub fn dotnet(own: &str) -> Result<PathBuf> {
    let own = own.trim();
    if own.is_empty() {
        let first = all().into_iter().next();
        return first
            .map(|(_, program)| program)
            .ok_or_else(|| Error::new("csharp.dotnet-missing"));
    }
    chosen::chosen(Path::new(own), &[DOTNET])
        .ok_or_else(|| Error::new("csharp.program-not-found").with("path", own))
}

/// Every netcoredbg on the `PATH`.
pub fn debuggers() -> Vec<PathBuf> {
    chosen::on_path(&[crate::debugging::PROGRAM])
}

/// Every language server of this computer.
pub fn servers() -> Vec<PathBuf> {
    let mut found = chosen::on_path(&[SERVER]);
    let tools = home().map(|home| home.join(".dotnet/tools"));
    let own = tools.and_then(|tools| chosen::chosen(&tools, &[SERVER]));
    found.extend(own.filter(|own| !found.contains(own)));
    found
}

/// The language server: `own` where the user chose one, else one that is installed.
pub fn server(own: &str) -> Result<Option<PathBuf>> {
    let own = own.trim();
    if own.is_empty() {
        return Ok(servers().into_iter().next());
    }
    chosen::chosen(Path::new(own), &[SERVER])
        .map(Some)
        .ok_or_else(|| Error::new("csharp.program-not-found").with("path", own))
}
