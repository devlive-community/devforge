//! Running the git command: found on the `PATH` or where installers put it, run in a
//! repository with what it reads given on its standard input, never asking the user anything
//! (no terminal prompt, no pager, no optional locks a running IDE would hold).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use devforge_base::{Error, Result};

/// Where installers put git when it is not on the `PATH` an app started from the desktop has.
const PLACES: &[&str] = if cfg!(windows) {
    &[
        r"C:\Program Files\Git\cmd\git.exe",
        r"C:\Program Files (x86)\Git\cmd\git.exe",
    ]
} else {
    &[
        "/opt/homebrew/bin/git",
        "/usr/local/bin/git",
        "/usr/bin/git",
    ]
};

/// The git executable: the first on `path` (a `PATH` value), else one of the usual places.
pub fn find(path: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    let name = if cfg!(windows) { "git.exe" } else { "git" };
    path.into_iter()
        .flat_map(std::env::split_paths)
        .map(|dir| dir.join(name))
        .chain(PLACES.iter().map(PathBuf::from))
        .find(|candidate| candidate.is_file())
}

/// The git command of this machine.
#[derive(Debug, Clone)]
pub struct Git {
    program: PathBuf,
}

impl Git {
    pub fn new(program: PathBuf) -> Self {
        Self { program }
    }

    /// The git on this machine; `git.not-installed` when there is none.
    pub fn located() -> Result<Self> {
        find(std::env::var_os("PATH").as_deref())
            .map(Self::new)
            .ok_or_else(|| Error::new("git.not-installed"))
    }

    /// Runs git with `args` in `root`, `input` on its standard input; its output when it
    /// succeeds, else `git.failed` with what it said.
    pub fn run(&self, root: &Path, args: &[&str], input: Option<&[u8]>) -> Result<Vec<u8>> {
        self.run_with(root, args, input, &[])
    }

    /// Like [`Git::run`], with `env` set for git too.
    pub fn run_with(
        &self,
        root: &Path,
        args: &[&str],
        input: Option<&[u8]>,
        env: &[(&str, &str)],
    ) -> Result<Vec<u8>> {
        let mut command = Command::new(&self.program);
        command
            .current_dir(root)
            .args([
                "--no-pager",
                "--literal-pathspecs",
                "-c",
                "core.quotepath=false",
            ])
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .envs(env.iter().copied())
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let failed = |reason: String| {
            Error::new("git.failed")
                .with("command", args.first().copied().unwrap_or_default())
                .with("reason", reason)
        };
        let mut child = command.spawn().map_err(|e| failed(e.to_string()))?;
        if let (Some(bytes), Some(mut stdin)) = (input, child.stdin.take()) {
            // A git that stopped reading early says why on its error stream.
            let _ = stdin.write_all(bytes);
        }
        let output = child
            .wait_with_output()
            .map_err(|e| failed(e.to_string()))?;
        if output.status.success() {
            return Ok(output.stdout);
        }
        let said = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let said = if said.is_empty() {
            String::from_utf8_lossy(&output.stdout).trim().to_string()
        } else {
            said
        };
        Err(failed(said))
    }

    /// Like [`Git::run`], with the output as text.
    pub fn text(&self, root: &Path, args: &[&str], input: Option<&[u8]>) -> Result<String> {
        self.run(root, args, input)
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
    }
}

/// `paths` as git reads path specs from its standard input with `--pathspec-file-nul`.
pub fn pathspecs<S: AsRef<str>>(paths: &[S]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for path in paths {
        bytes.extend_from_slice(path.as_ref().as_bytes());
        bytes.push(0);
    }
    bytes
}

#[cfg(test)]
#[path = "git_test.rs"]
mod tests;
