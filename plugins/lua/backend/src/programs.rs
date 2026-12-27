//! The Lua programs of this computer, and what each is.

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_native::chosen;
use devforge_native::sdk::{self, Place, Sdk};

/// The kind of toolchain a Lua is.
pub const KIND: &str = "lua";
/// What the interpreter is called in an SDK.
pub const LUA: &str = "lua";
/// The names it goes by.
pub const LUAS: &[&str] = &[
    "lua", "luajit", "lua5.5", "lua5.4", "lua5.3", "lua5.2", "lua5.1", "lua54", "lua53", "lua51",
];
/// The language servers the plugin can start, the first there is, with their arguments.
pub const SERVERS: &[(&str, &[&str])] = &[("lua-language-server", &[])];

fn variable(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// The folders to look for a Lua in.
fn places() -> Vec<Place> {
    let mut places = sdk::on_path();
    if let Some(home) = variable(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) {
        for (how, folder) in [
            ("asdf", ".asdf/installs/lua"),
            ("mise", ".local/share/mise/installs/lua"),
        ] {
            places.extend(sdk::beside(how, &home.join(folder), "bin"));
        }
    }
    if cfg!(target_os = "macos") {
        for parent in ["/opt/homebrew/opt", "/usr/local/opt"] {
            let kept = sdk::beside("Homebrew", Path::new(parent), "bin");
            places.extend(kept.into_iter().filter(|place| {
                let folder = place.folder.parent().and_then(Path::file_name);
                folder.is_some_and(|name| name.to_string_lossy().starts_with("lua"))
            }));
        }
    }
    places
}

/// Every Lua of this computer, the one used first.
pub fn all() -> Vec<(&'static str, PathBuf)> {
    sdk::programs_in(LUAS, &places())
}

/// What the Lua at `program` is.
pub fn describe(program: &Path) -> Option<Sdk> {
    let script = "print(_VERSION) print(jit and jit.version or '') print(jit and jit.arch or '')";
    let said = sdk::ask_without(program, &["-e", script], &["LUA_INIT"])?;
    let mut lines = said.lines().map(str::trim);
    let version = lines.next()?;
    let jit = lines.next().filter(|jit| !jit.is_empty());
    let arch = lines.next().unwrap_or_default().to_string();
    Some(Sdk {
        vendor: jit.map(|_| "LuaJIT".to_string()),
        version: sdk::version(jit.unwrap_or(version))?,
        arch,
        home: std::fs::canonicalize(program).ok()?,
        programs: vec![(LUA, program.to_path_buf())],
    })
}

/// The Lua to use: `own` where the user chose one, else the first of this computer.
pub fn lua(own: &str) -> Result<PathBuf> {
    let own = own.trim();
    if own.is_empty() {
        let first = all().into_iter().next();
        return first
            .map(|(_, program)| program)
            .ok_or_else(|| Error::new("lua.missing"));
    }
    chosen::chosen(Path::new(own), LUAS)
        .ok_or_else(|| Error::new("lua.program-not-found").with("path", own))
}

/// The language server and its arguments: `own` where the user chose one, else the first there
/// is on the `PATH`.
pub fn server(own: &str) -> Result<Option<(PathBuf, &'static [&'static str])>> {
    let own = own.trim();
    if own.is_empty() {
        return Ok(SERVERS.iter().find_map(|(name, args)| {
            let program = chosen::on_path(&[*name]).into_iter().next()?;
            Some((program, *args))
        }));
    }
    let names: Vec<&str> = SERVERS.iter().map(|(name, _)| *name).collect();
    let program = chosen::chosen(Path::new(own), &names)
        .ok_or_else(|| Error::new("lua.program-not-found").with("path", own))?;
    Ok(Some((program, SERVERS[0].1)))
}

/// The program that runs tests: `own` where the user chose one, else that of the project, one
/// on the `PATH`, or where LuaRocks puts it for the user.
pub fn busted(own: &str, project: &Path) -> Result<PathBuf> {
    const NAMES: &[&str] = &["busted"];
    let own = own.trim();
    if !own.is_empty() {
        return chosen::chosen(&project.join(own), NAMES)
            .ok_or_else(|| Error::new("lua.program-not-found").with("path", own));
    }
    let home = variable(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    let user = home.and_then(|home| chosen::chosen(&home.join(".luarocks/bin"), NAMES));
    chosen::chosen(&project.join("lua_modules/bin"), NAMES)
        .or_else(|| chosen::on_path(NAMES).into_iter().next())
        .or(user)
        .ok_or_else(|| Error::new("lua.busted-missing"))
}
