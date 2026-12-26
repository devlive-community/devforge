//! The Node.js runtimes on this computer, and the programs of the one a project uses.

use std::path::{Path, PathBuf};

use devforge_native::chosen::within;
use devforge_native::programs::{Variable, home, path_with, variable};
use devforge_native::sdk::{self, Place, Sdk};
use serde_json::{Value, json};

use crate::run::on_path;

/// The kind of toolchain they are.
pub const KIND: &str = "node";

const ASK: &str = "console.log(JSON.stringify([process.version, process.execPath, process.arch]))";

/// Every `node` of this computer.
pub fn all(variable: &Variable<'_>) -> Vec<(&'static str, PathBuf)> {
    let mut places = sdk::on_path();
    let inner = if cfg!(windows) { "" } else { "bin" };
    let mut kept = |how, parent: PathBuf, inner: &str| {
        places.extend(sdk::beside(how, &parent, inner));
    };
    if let Some(home) = home(variable) {
        let nvm = variable("NVM_DIR").map_or_else(|| home.join(".nvm"), PathBuf::from);
        kept("nvm", nvm.join("versions/node"), "bin");
        let fnm = if cfg!(windows) {
            "AppData/Roaming/fnm"
        } else if cfg!(target_os = "macos") {
            "Library/Application Support/fnm"
        } else {
            ".local/share/fnm"
        };
        let installation = Path::new("installation").join(inner);
        for root in [home.join(fnm), home.join(".fnm")] {
            let inner = installation.to_string_lossy();
            kept("fnm", root.join("node-versions"), &inner);
        }
        kept("volta", home.join(".volta/tools/image/node"), inner);
        kept("asdf", home.join(".asdf/installs/nodejs"), "bin");
        kept("mise", home.join(".local/share/mise/installs/node"), "bin");
        kept("nodenv", home.join(".nodenv/versions"), "bin");
    }
    if cfg!(windows) {
        if let Some(nvm) = variable("NVM_HOME") {
            kept("nvm", nvm.into(), "");
        }
        places.push(Place {
            how: "nodejs.org",
            folder: "C:\\Program Files\\nodejs".into(),
        });
    } else {
        kept("n", "/usr/local/n/versions/node".into(), "bin");
        for parent in ["/opt/homebrew/opt", "/usr/local/opt"] {
            let all = sdk::beside("Homebrew", Path::new(parent), "bin");
            places.extend(all.into_iter().filter(|place| {
                let formula = place.folder.parent().and_then(Path::file_name);
                formula.is_some_and(|name| name.to_string_lossy().starts_with("node"))
            }));
        }
    }
    sdk::programs_in(&["node"], &places)
}

/// What the `node` at `program` is.
pub fn describe(program: &Path) -> Option<Sdk> {
    let said = sdk::ask_without(program, &["-e", ASK], &["NODE_OPTIONS"])?;
    let (version, own, arch): (String, PathBuf, String) =
        serde_json::from_str(said.lines().last()?).ok()?;
    let folder = own.parent()?;
    let home = if cfg!(windows) {
        folder
    } else {
        folder.parent()?
    };
    let mut programs = vec![("node", own.clone())];
    for name in ["npm", "npx"] {
        let found = within(&[name], [folder.to_path_buf()]);
        programs.extend(found.into_iter().map(|path| (name, path)));
    }
    Some(Sdk {
        vendor: None,
        version: sdk::version(&version)?,
        arch,
        home: home.to_path_buf(),
        programs,
    })
}

/// The Node.js of a project.
#[derive(Debug, Clone, Default)]
pub struct Node {
    /// Of the runtime chosen for it; none for the one on the `PATH`.
    program: Option<PathBuf>,
}

impl Node {
    /// The one `bound` says, the registry's answer.
    pub fn of(bound: &Value) -> Self {
        Self {
            program: sdk::program(bound, "node"),
        }
    }

    /// The program `name`: one beside its `node`, else one on the `PATH`.
    pub fn find(&self, name: &str) -> Option<PathBuf> {
        if name == "node" && self.program.is_some() {
            return self.program.clone();
        }
        let folder = self.program.as_deref().and_then(Path::parent);
        let beside = folder.map(|folder| within(&[name], [folder.to_path_buf()]));
        beside
            .and_then(|found| found.into_iter().next())
            .or_else(|| on_path(name))
    }

    /// `launch` with the `PATH` on which what it starts finds the same `node`, unless the
    /// configuration says its own.
    pub fn first(&self, mut launch: Value) -> Value {
        let path = self.program.as_deref();
        if let Some(path) = path.and_then(|node| path_with(node, &variable))
            && launch["env"]["PATH"].is_null()
        {
            launch["env"]["PATH"] = json!(path);
        }
        launch
    }
}

#[cfg(test)]
#[path = "sdks_test.rs"]
mod tests;
