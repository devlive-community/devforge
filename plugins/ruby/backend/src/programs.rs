//! The Ruby programs of this computer, and what each is.

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_native::chosen;
use devforge_native::sdk::{self, Place, Sdk};

/// The kind of toolchain a Ruby is.
pub const KIND: &str = "ruby";
/// What the interpreter is called.
pub const RUBY: &str = "ruby";
/// The language servers the plugin can start, the first there is, with their arguments.
pub const SERVERS: &[(&str, &[&str])] = &[("ruby-lsp", &[]), ("solargraph", &["stdio"])];

fn variable(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// The folders to look for a Ruby in.
fn places() -> Vec<Place> {
    let mut places = sdk::on_path();
    if let Some(home) = variable(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) {
        for (how, folder) in [
            ("rbenv", ".rbenv/versions"),
            ("rvm", ".rvm/rubies"),
            ("chruby", ".rubies"),
            ("asdf", ".asdf/installs/ruby"),
            ("mise", ".local/share/mise/installs/ruby"),
        ] {
            places.extend(sdk::beside(how, &home.join(folder), "bin"));
        }
    }
    let kept = |how, parent: &str, inner: &str, start: &str| {
        let kept = sdk::beside(how, Path::new(parent), inner);
        let starts = |place: &Place| {
            let folder = if inner.is_empty() {
                Some(place.folder.as_path())
            } else {
                place.folder.parent()
            };
            let name = folder.and_then(Path::file_name).unwrap_or_default();
            name.to_string_lossy().to_lowercase().starts_with(start)
        };
        kept.into_iter().filter(starts).collect::<Vec<_>>()
    };
    if cfg!(target_os = "macos") {
        for parent in ["/opt/homebrew/opt", "/usr/local/opt"] {
            places.extend(kept("Homebrew", parent, "bin", "ruby"));
        }
    } else if cfg!(windows) {
        places.extend(kept("RubyInstaller", "C:\\", "bin", "ruby"));
    }
    places
}

/// Every Ruby of this computer, the one used first.
pub fn all() -> Vec<(&'static str, PathBuf)> {
    sdk::programs_in(&[RUBY], &places())
}

/// What the Ruby at `program` is.
pub fn describe(program: &Path) -> Option<Sdk> {
    let script =
        "puts RUBY_VERSION, RUBY_ENGINE, RbConfig::CONFIG['host_cpu'], RbConfig::CONFIG['prefix']";
    let said = sdk::ask_without(program, &["-e", script], &["RUBYOPT", "RUBYLIB"])?;
    let mut lines = said.lines().map(str::trim);
    let version = sdk::version(lines.next()?)?;
    let engine = lines.next().filter(|engine| *engine != "ruby");
    let arch = lines.next()?.to_string();
    let home = PathBuf::from(lines.next()?);
    let home = if sdk::shared(&home) {
        std::fs::canonicalize(program).ok()?
    } else {
        home
    };
    Some(Sdk {
        vendor: engine.map(ToString::to_string),
        version,
        arch,
        home,
        programs: vec![(RUBY, program.to_path_buf())],
    })
}

/// The Ruby to use: `own` where the user chose one, else the first of this computer.
pub fn ruby(own: &str) -> Result<PathBuf> {
    let own = own.trim();
    if own.is_empty() {
        let first = all().into_iter().next();
        return first
            .map(|(_, program)| program)
            .ok_or_else(|| Error::new("ruby.missing"));
    }
    chosen::chosen(Path::new(own), &[RUBY])
        .ok_or_else(|| Error::new("ruby.program-not-found").with("path", own))
}

/// The language server and its arguments: `own` where the user chose one, else one beside
/// `ruby`, else one on the `PATH`.
pub fn server(
    own: &str,
    ruby: Option<&Path>,
) -> Result<Option<(PathBuf, &'static [&'static str])>> {
    let own = own.trim();
    if own.is_empty() {
        let beside = ruby.and_then(Path::parent);
        return Ok(SERVERS.iter().find_map(|(name, args)| {
            let beside = beside.and_then(|folder| chosen::chosen(folder, &[*name]));
            let found = beside.or_else(|| chosen::on_path(&[*name]).into_iter().next());
            Some((found?, *args))
        }));
    }
    let names: Vec<&str> = SERVERS.iter().map(|(name, _)| *name).collect();
    let program = chosen::chosen(Path::new(own), &names)
        .ok_or_else(|| Error::new("ruby.program-not-found").with("path", own))?;
    let name = program.file_name().unwrap_or_default().to_string_lossy();
    let known = SERVERS.iter().find(|(server, _)| name.starts_with(server));
    let args = known.map_or(SERVERS[0].1, |(_, args)| *args);
    Ok(Some((program, args)))
}
