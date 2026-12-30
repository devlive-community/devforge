//! An SDK whose makers offer no build that runs from any folder: the package manager of the
//! system installs it. What a provider of the toolchains plugin answers to `remoteOptions`,
//! `listRemote` and `resolve`, which here says what to run: `{run: {program, args, env}}`.

use std::path::{Path, PathBuf};
use std::process::Command;

use devforge_base::{Error, Result, programs::quiet};
use serde_json::{Value, json};

/// The packages of an SDK.
#[derive(Debug, Clone, Copy, Default)]
pub struct Managed {
    /// Homebrew's formulas, the one to prefer first; each is an SDK of its own.
    pub brew: &'static [&'static str],
    /// Formulas installed with each of them.
    pub brew_with: &'static [&'static str],
    /// winget's packages, the one to prefer first, with their versions.
    pub winget: &'static [(&'static str, &'static str)],
    /// The packages of Debian and Ubuntu, of Fedora and of Arch, installed together.
    pub apt: &'static [&'static str],
    pub dnf: &'static [&'static str],
    pub pacman: &'static [&'static str],
}

/// What keeps Homebrew to what was agreed to: the version that was shown, and nothing of the user's
/// replaced by a newer one because it was named too.
const BREW_ENV: &[(&str, &str)] = &[
    ("HOMEBREW_NO_AUTO_UPDATE", "1"),
    ("HOMEBREW_NO_INSTALL_UPGRADE", "1"),
];

/// A package manager on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Manager {
    Brew(PathBuf),
    Winget,
    /// One of Linux, with what lets the user approve it.
    Linux(&'static str),
}

/// The package manager of this computer, if there is one.
fn manager() -> Option<Manager> {
    let here = |program: &&str| Path::new(program).is_file();
    if cfg!(windows) {
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from)?;
        let winget = local.join("Microsoft/WindowsApps/winget.exe");
        return winget.symlink_metadata().is_ok().then_some(Manager::Winget);
    }
    let brews = [
        "/opt/homebrew/bin/brew",
        "/usr/local/bin/brew",
        "/home/linuxbrew/.linuxbrew/bin/brew",
    ];
    // Homebrew's own variable says which one it is: no other is used then.
    let brew = match std::env::var_os("HOMEBREW_PREFIX") {
        Some(own) => Some(Path::new(&own).join("bin/brew")).filter(|brew| brew.is_file()),
        None => brews.iter().find(|brew| here(brew)).map(PathBuf::from),
    };
    if let Some(brew) = brew {
        return Some(Manager::Brew(brew));
    }
    let linux = ["/usr/bin/apt-get", "/usr/bin/dnf", "/usr/bin/pacman"];
    // Its own window asks for the password.
    let approved = here(&"/usr/bin/pkexec");
    linux
        .into_iter()
        .find(|program| approved && here(program))
        .map(Manager::Linux)
}

impl Manager {
    /// Its id and name.
    fn vendor(&self) -> (&'static str, &'static str) {
        match self {
            Self::Brew(_) => ("homebrew", "Homebrew"),
            Self::Winget => ("winget", "winget"),
            Self::Linux("/usr/bin/apt-get") => ("apt", "APT"),
            Self::Linux("/usr/bin/dnf") => ("dnf", "DNF"),
            Self::Linux(_) => ("pacman", "pacman"),
        }
    }
}

impl Managed {
    /// The packages there are, by id and version, empty for the one the system has.
    fn packages(&self, manager: &Manager) -> Result<Vec<(String, String)>> {
        Ok(match manager {
            Manager::Brew(brew) => {
                let mut command = Command::new(brew);
                command
                    .args(["info", "--json=v2", "--formula"])
                    .args(self.brew)
                    .envs(BREW_ENV.iter().copied())
                    .current_dir(std::env::temp_dir());
                quiet(&mut command);
                let failed = |reason: String| {
                    Error::new("toolchain.manager-failed")
                        .with("name", "Homebrew")
                        .with("reason", reason)
                };
                let said = command.output().map_err(|e| failed(e.to_string()))?;
                let said = serde_json::from_slice(&said.stdout)
                    .map_err(|_| failed(String::from_utf8_lossy(&said.stderr).trim().into()))?;
                self.formulas(&said)
            }
            Manager::Winget => {
                let packages = self.winget.iter();
                packages
                    .map(|(id, v)| ((*id).into(), (*v).into()))
                    .collect()
            }
            Manager::Linux(_) => {
                let packages = self.linux(manager).join(" ");
                Vec::from_iter((!packages.is_empty()).then_some((packages, String::new())))
            }
        })
    }

    /// The formulas of `info` that can be installed, in the order of [`Self::brew`].
    fn formulas(&self, info: &Value) -> Vec<(String, String)> {
        let known = info["formulae"].as_array().cloned().unwrap_or_default();
        let version = |name: &str| {
            let formula = known.iter().find(|f| f["name"] == name)?;
            let there = formula["installed"]
                .as_array()
                .is_some_and(|i| !i.is_empty());
            let off = formula["disabled"] == true || there;
            let version = formula["versions"]["stable"].as_str().filter(|_| !off)?;
            Some((name.to_string(), version.to_string()))
        };
        self.brew.iter().filter_map(|name| version(name)).collect()
    }

    fn linux(&self, manager: &Manager) -> &'static [&'static str] {
        match manager.vendor().0 {
            "apt" => self.apt,
            "dnf" => self.dnf,
            _ => self.pacman,
        }
    }

    /// What installs the package `id`.
    fn run(&self, manager: &Manager, id: &str) -> Option<(String, Vec<String>)> {
        let own = |args: &[&str]| args.iter().map(|arg| (*arg).to_string()).collect();
        match manager {
            Manager::Brew(brew) => {
                let formula = self.brew.iter().find(|formula| **formula == id)?;
                let args = [&["install", "--formula", *formula], self.brew_with].concat();
                Some((brew.display().to_string(), own(&args)))
            }
            Manager::Winget => {
                let (id, _) = self.winget.iter().find(|(known, _)| *known == id)?;
                let args = ["install", "--exact", "--id", id, "--source", "winget"];
                let args = [&args[..], &["--disable-interactivity"]].concat();
                Some(("winget".into(), own(&args)))
            }
            Manager::Linux(program) => {
                let packages = self.linux(manager);
                let how: &[&str] = if *program == "/usr/bin/pacman" {
                    &["-S", "--noconfirm", "--needed"]
                } else {
                    &["install", "-y"]
                };
                let args = [&[*program], how, packages].concat();
                (packages.join(" ") == id).then(|| ("/usr/bin/pkexec".into(), own(&args)))
            }
        }
    }

    /// The answer to `method` of the provider; none when it is not about downloads.
    pub fn answer(&self, method: &str, args: &Value) -> Option<Result<Value>> {
        matches!(method, "remoteOptions" | "listRemote" | "resolve").then(|| {
            let manager = manager().ok_or_else(|| Error::new("toolchain.manager-missing"))?;
            self.of(&manager, method, args)
        })
    }

    fn of(&self, manager: &Manager, method: &str, args: &Value) -> Result<Value> {
        let (vendor, name) = manager.vendor();
        match method {
            "remoteOptions" => {
                Ok(json!({ "vendors": [{ "id": vendor, "name": name }], "versions": [] }))
            }
            "listRemote" => {
                let wanted = args["version"].as_str().unwrap_or_default();
                let packages = self.packages(manager)?;
                let packages = packages.into_iter().filter(|(_, version)| {
                    let rest = version.strip_prefix(wanted);
                    version.is_empty()
                        || rest.is_some_and(|r| r.is_empty() || r.starts_with('.'))
                        || wanted.is_empty()
                });
                let packages = packages.map(|(id, version)| {
                    json!({ "id": id, "vendor": vendor, "vendorName": format!("{name} · {id}"),
                        "version": version, "arch": "", "system": name })
                });
                Ok(json!({ "packages": packages.collect::<Vec<_>>() }))
            }
            _ => {
                let id = args["id"].as_str().unwrap_or_default();
                let (program, args) = self
                    .run(manager, id)
                    .ok_or_else(|| Error::new("toolchain.package-unknown").with("id", id))?;
                let env: &[(&str, &str)] = match manager {
                    Manager::Brew(_) => BREW_ENV,
                    _ => &[],
                };
                let env: serde_json::Map<String, Value> =
                    env.iter().map(|(k, v)| ((*k).into(), json!(v))).collect();
                Ok(json!({ "run": { "program": program, "args": args, "env": env } }))
            }
        }
    }
}

#[cfg(test)]
#[path = "managers_test.rs"]
mod tests;
