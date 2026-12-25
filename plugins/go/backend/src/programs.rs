//! The programs the plugin uses: `go` itself, and `gopls` and `dlv`, which `go install` puts
//! into a folder that is often not on the `PATH`.

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};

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

/// The program `name` in one of `folders`.
fn within(folders: impl IntoIterator<Item = PathBuf>, name: &str) -> Option<PathBuf> {
    let file = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    folders
        .into_iter()
        .map(|folder| folder.join(&file))
        .find(|candidate| candidate.is_file())
}

fn path(variable: &Variable<'_>) -> Vec<PathBuf> {
    let path = variable("PATH").unwrap_or_default();
    std::env::split_paths(&path).collect()
}

/// The user's own program, if one is chosen.
fn own(chosen: &str) -> Result<Option<PathBuf>> {
    let chosen = chosen.trim();
    if chosen.is_empty() {
        return Ok(None);
    }
    let program = PathBuf::from(chosen);
    if program.is_file() {
        Ok(Some(program))
    } else {
        Err(Error::new("go.program-not-found").with("path", chosen))
    }
}

/// The `go` to use: `chosen` in the settings, that on the `PATH`, or where its installer puts it.
pub fn go(chosen: &str, variable: &Variable<'_>) -> Result<PathBuf> {
    if let Some(own) = own(chosen)? {
        return Ok(own);
    }
    let mut folders = path(variable);
    if let Some(root) = variable("GOROOT") {
        folders.push(Path::new(&root).join("bin"));
    }
    folders.push(if cfg!(windows) {
        PathBuf::from("C:\\Program Files\\Go\\bin")
    } else {
        PathBuf::from("/usr/local/go/bin")
    });
    within(folders, "go").ok_or_else(|| Error::new("go.missing"))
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
    if let Some(own) = own(chosen)? {
        return Ok(Some(own));
    }
    let mut folders = path(variable);
    folders.extend(installed(variable));
    Ok(within(folders, tool.name))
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
