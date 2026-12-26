//! The programs the plugin uses: `go` itself, and `gopls` and `dlv`, which `go install` puts
//! into a folder that is often not on the `PATH`.

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_native::chosen;
use devforge_native::sdk::{self, Place, Sdk};

/// A program that `go install` installs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tool {
    pub name: &'static str,
    /// What is installed.
    pub package: &'static str,
    /// The setting that names the user's own.
    pub setting: &'static str,
}

pub const GOPLS: Tool = Tool {
    name: "gopls",
    package: "golang.org/x/tools/gopls@latest",
    setting: "go.gopls",
};

pub const DELVE: Tool = Tool {
    name: "dlv",
    package: "github.com/go-delve/delve/cmd/dlv@latest",
    setting: "go.delve",
};

pub const TOOLS: [Tool; 2] = [GOPLS, DELVE];

/// Reads a variable of the environment.
pub type Variable<'a> = dyn Fn(&str) -> Option<String> + 'a;

pub fn variable(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

fn home(variable: &Variable<'_>) -> Option<PathBuf> {
    variable(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

fn path(variable: &Variable<'_>) -> Vec<PathBuf> {
    let path = variable("PATH").unwrap_or_default();
    std::env::split_paths(&path).collect()
}

/// The user's own program `name`, if one is chosen: itself, or a folder it is in.
fn own(name: &str, chosen: &str) -> Result<Option<PathBuf>> {
    let chosen = chosen.trim();
    if chosen.is_empty() {
        return Ok(None);
    }
    match chosen::chosen(Path::new(chosen), &[name]) {
        Some(program) => Ok(Some(program)),
        None => Err(Error::new("go.program-not-found").with("path", chosen)),
    }
}

/// The `go` to use: `chosen` in the settings, that on the `PATH`, or where its installer puts it.
pub fn go(chosen: &str, variable: &Variable<'_>) -> Result<PathBuf> {
    if let Some(own) = own("go", chosen)? {
        return Ok(own);
    }
    let found = all_go(variable).into_iter().next();
    found.ok_or_else(|| Error::new("go.missing"))
}

/// The kind of toolchain the SDKs of Go are.
pub const KIND: &str = "go";

/// Every `go` of this computer, with those version managers and `go install` keep.
pub fn sdks(variable: &Variable<'_>) -> Vec<(&'static str, PathBuf)> {
    let mut places = sdk::on_path();
    places.extend(variable("GOROOT").map(|root| Place {
        how: "GOROOT",
        folder: Path::new(&root).join("bin"),
    }));
    let usual = if cfg!(windows) {
        "C:\\Program Files\\Go\\bin"
    } else {
        "/usr/local/go/bin"
    };
    places.push(Place {
        how: "go.dev",
        folder: usual.into(),
    });
    if let Some(home) = home(variable) {
        // `go install golang.org/dl/go1.22.1@latest` and `go1.22.1 download`.
        places.extend(sdk::beside("golang.org/dl", &home.join("sdk"), "bin"));
        places.extend(sdk::beside("goenv", &home.join(".goenv/versions"), "bin"));
        places.extend(sdk::beside(
            "asdf",
            &home.join(".asdf/installs/golang"),
            "go/bin",
        ));
        places.extend(sdk::beside(
            "mise",
            &home.join(".local/share/mise/installs/go"),
            "bin",
        ));
        // What `go` itself downloads for modules that ask for another version.
        places.extend(sdk::beside(
            "go",
            &home.join("go/pkg/mod/golang.org"),
            "bin",
        ));
    }
    if cfg!(target_os = "macos") {
        for parent in ["/opt/homebrew/opt", "/usr/local/opt"] {
            let kept = sdk::beside("Homebrew", Path::new(parent), "bin");
            places.extend(kept.into_iter().filter(|place| {
                let formula = place.folder.parent().and_then(Path::file_name);
                formula.is_some_and(|name| name.to_string_lossy().starts_with("go@"))
            }));
        }
    } else if cfg!(target_os = "linux") {
        let kept = sdk::beside("system", Path::new("/usr/lib"), "bin");
        places.extend(kept.into_iter().filter(|place| {
            let folder = place.folder.parent().and_then(Path::file_name);
            folder.is_some_and(|name| name.to_string_lossy().starts_with("go-"))
        }));
    }
    sdk::programs_in(&["go"], &places)
}

/// What the `go` at `program` is.
pub fn describe(program: &Path) -> Option<Sdk> {
    let said = sdk::ask_without(
        program,
        &["env", "GOVERSION", "GOROOT", "GOHOSTARCH"],
        &["GOROOT", "GOFLAGS"],
    )?;
    let mut lines = said.lines();
    let version = sdk::version(lines.next()?)?;
    let home = PathBuf::from(lines.next()?.trim());
    let arch = lines.next().unwrap_or_default().trim().to_string();
    let own = home
        .join("bin")
        .join(format!("go{}", std::env::consts::EXE_SUFFIX));
    Some(Sdk {
        vendor: None,
        version,
        arch,
        programs: vec![(
            "go",
            if own.is_file() {
                own
            } else {
                program.to_path_buf()
            },
        )],
        home,
    })
}

/// Every `go` of this computer, the one used first.
pub fn all_go(variable: &Variable<'_>) -> Vec<PathBuf> {
    let mut folders = path(variable);
    if let Some(root) = variable("GOROOT") {
        folders.push(Path::new(&root).join("bin"));
    }
    folders.push(if cfg!(windows) {
        PathBuf::from("C:\\Program Files\\Go\\bin")
    } else {
        PathBuf::from("/usr/local/go/bin")
    });
    chosen::within(&["go"], folders)
}

/// The folders `go install` puts programs into.
fn installed(variable: &Variable<'_>) -> Vec<PathBuf> {
    let mut folders = Vec::new();
    folders.extend(variable("GOBIN").map(PathBuf::from));
    let home = variable(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    let paths = variable("GOPATH");
    match (paths, home) {
        (Some(paths), _) => {
            folders.extend(std::env::split_paths(&paths).map(|path| path.join("bin")));
        }
        (None, Some(home)) => folders.push(Path::new(&home).join("go").join("bin")),
        (None, None) => {}
    }
    folders
}

/// Where `tool` is: as `chosen` in the settings, else as installed; none when it is not.
pub fn tool(tool: Tool, chosen: &str, variable: &Variable<'_>) -> Result<Option<PathBuf>> {
    if let Some(own) = own(tool.name, chosen)? {
        return Ok(Some(own));
    }
    Ok(all_of(tool, variable).into_iter().next())
}

/// Every `tool` of this computer, the one used first.
pub fn all_of(tool: Tool, variable: &Variable<'_>) -> Vec<PathBuf> {
    let mut folders = path(variable);
    folders.extend(installed(variable));
    chosen::within(&[tool.name], folders)
}

/// The `PATH` for what itself starts `go`: with the folder of the one in use at its start.
pub fn path_with(go: &Path, variable: &Variable<'_>) -> Option<String> {
    let folder = go.parent()?.to_path_buf();
    let mut folders = path(variable);
    if folders.first() == Some(&folder) {
        return None;
    }
    folders.insert(0, folder);
    let joined = std::env::join_paths(folders).ok()?;
    Some(joined.to_string_lossy().into_owned())
}

#[cfg(test)]
#[path = "programs_test.rs"]
mod tests;
