//! The PHP programs of this computer, and what each brings.

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_native::chosen;
use devforge_native::sdk::{self, Place, Sdk};

/// The kind of toolchain a PHP is.
pub const KIND: &str = "php";
/// What the interpreter is called.
pub const PHP: &str = "php";
/// The language servers the plugin can start, the first there is, with their arguments.
pub const SERVERS: &[(&str, &[&str])] = &[
    ("intelephense", &["--stdio"]),
    ("phpactor", &["language-server"]),
];

fn variable(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// The folders to look for a PHP in.
fn places() -> Vec<Place> {
    let mut places = sdk::on_path();
    if let Some(home) = variable(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) {
        places.extend(sdk::beside("phpenv", &home.join(".phpenv/versions"), "bin"));
        places.extend(sdk::beside("phpbrew", &home.join(".phpbrew/php"), "bin"));
        places.extend(sdk::beside("asdf", &home.join(".asdf/installs/php"), "bin"));
        let mise = home.join(".local/share/mise/installs/php");
        places.extend(sdk::beside("mise", &mise, "bin"));
    }
    if cfg!(target_os = "macos") {
        for parent in ["/opt/homebrew/opt", "/usr/local/opt"] {
            let kept = sdk::beside("Homebrew", Path::new(parent), "bin");
            places.extend(kept.into_iter().filter(|place| {
                let formula = place.folder.parent().and_then(Path::file_name);
                formula.is_some_and(|name| name.to_string_lossy().starts_with("php"))
            }));
        }
    } else if cfg!(windows) {
        for (how, parent) in [
            ("XAMPP", "C:\\xampp"),
            ("PHP", "C:\\"),
            ("PHP", "C:\\tools"),
            ("WampServer", "C:\\wamp64\\bin\\php"),
            ("Laragon", "C:\\laragon\\bin\\php"),
        ] {
            let kept = sdk::beside(how, Path::new(parent), "");
            places.extend(kept.into_iter().filter(|place| {
                let name = place.folder.file_name().unwrap_or_default();
                name.to_string_lossy().to_lowercase().starts_with("php")
            }));
        }
    }
    places
}

/// Every PHP of this computer, the one used first.
pub fn all() -> Vec<(&'static str, PathBuf)> {
    sdk::programs_in(&[PHP], &places())
}

/// What the PHP at `program` is.
pub fn describe(program: &Path) -> Option<Sdk> {
    let said = sdk::ask(program, &["-r", "echo PHP_VERSION, ' ', php_uname('m');"])?;
    let (version, arch) = said.lines().last()?.split_once(' ')?;
    // One of Homebrew's is reached through a link that does not say its version.
    let real = std::fs::canonicalize(program).ok()?;
    let folder = real.parent()?;
    let home = match folder.parent() {
        Some(parent) if folder.ends_with("bin") => parent,
        _ => folder,
    };
    let home = if sdk::shared(home) { &real } else { home };
    Some(Sdk {
        vendor: None,
        version: sdk::version(version)?,
        arch: arch.trim().to_string(),
        home: home.to_path_buf(),
        programs: vec![(PHP, program.to_path_buf())],
    })
}

/// The PHP to use: `own` where the user chose one, else the first of this computer.
pub fn php(own: &str) -> Result<PathBuf> {
    let own = own.trim();
    if own.is_empty() {
        let first = all().into_iter().next();
        return first
            .map(|(_, program)| program)
            .ok_or_else(|| Error::new("php.missing"));
    }
    chosen::chosen(Path::new(own), &[PHP])
        .ok_or_else(|| Error::new("php.program-not-found").with("path", own))
}

/// The language server and its arguments: `own` where the user chose one, else one on the
/// `PATH`.
pub fn server(own: &str) -> Result<Option<(PathBuf, &'static [&'static str])>> {
    let own = own.trim();
    if own.is_empty() {
        return Ok(SERVERS.iter().find_map(|(name, args)| {
            let found = chosen::on_path(&[*name]).into_iter().next();
            Some((found?, *args))
        }));
    }
    let names: Vec<&str> = SERVERS.iter().map(|(name, _)| *name).collect();
    let program = chosen::chosen(Path::new(own), &names)
        .ok_or_else(|| Error::new("php.program-not-found").with("path", own))?;
    let name = program.file_name().unwrap_or_default().to_string_lossy();
    let known = SERVERS.iter().find(|(server, _)| name.starts_with(server));
    let args = known.map_or(SERVERS[0].1, |(_, args)| *args);
    Ok(Some((program, args)))
}
