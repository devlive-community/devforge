//! Finding the programs of the user's machine.
//!
//! An app started from the desktop gets the system's short `PATH`, not the one the user's
//! shell sets up, so what they installed themselves (`npx`, `mvn`, `docker`) is not on it.
//! [`search_path`] asks the shell once. macOS also has placeholders in `/usr/bin` for tools
//! that are not there: running one opens the system's offer to install them.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::Duration;

/// Folders of the system itself: a `PATH` of only these was not set up by the user's shell.
const SYSTEM: &[&str] = &[
    "/usr/bin",
    "/bin",
    "/usr/sbin",
    "/sbin",
    "/usr/local/bin",
    "/usr/local/sbin",
    "/usr/games",
    "/usr/local/games",
    "/snap/bin",
];

/// Where package managers put programs, for when the shell does not answer.
const USUAL: &[&str] = &["/opt/homebrew/bin", "/usr/local/bin"];

/// How long the user's shell may take to start.
const SHELL_TIME: Duration = Duration::from_secs(5);

/// Around the answer, as a shell's start-up files may print something too.
const MARK: &str = "__devforge_path__";

/// Where installers put Git.
const GIT_PLACES: &[&str] = if cfg!(windows) {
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

/// The `PATH` to look for programs on and to start them with: this process's, or the user's
/// shell's when this process was started from the desktop. The first call may wait for the
/// shell; later ones do not.
pub fn search_path() -> Option<&'static OsStr> {
    static FOUND: OnceLock<Option<OsString>> = OnceLock::new();
    FOUND
        .get_or_init(|| {
            let own = std::env::var_os("PATH");
            if cfg!(windows) || !is_short(own.as_deref()) {
                return own;
            }
            let shell = std::env::var_os("SHELL")
                .filter(|shell| !shell.is_empty())
                .unwrap_or_else(|| {
                    if cfg!(target_os = "macos") {
                        "/bin/zsh".into()
                    } else {
                        "/bin/bash".into()
                    }
                });
            let said = ask(Path::new(&shell), SHELL_TIME);
            Some(joined(said.as_deref(), own.as_deref()))
        })
        .as_deref()
}

/// Has Windows open no console window for `command`, which it does for each program that an
/// application without a console starts.
pub fn quiet(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(command, CREATE_NO_WINDOW);
    }
    command
}

/// The program and arguments that have the system's shell run `line`; start them with
/// [`give`], as `cmd` reads its line in its own way.
pub fn shell(line: &str) -> (&'static str, Vec<String>) {
    if cfg!(windows) {
        ("cmd", cmd_arguments(line))
    } else {
        ("sh", vec!["-c".into(), line.into()])
    }
}

/// Without the user's `AutoRun`. `cmd` ends at a line's end, so what lies on lines of their own
/// is put on one.
fn cmd_arguments(line: &str) -> Vec<String> {
    let lines: Vec<&str> = line
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    vec!["/D".into(), "/S".into(), "/C".into(), lines.join(" & ")]
}

/// Where [`UTF_8`] finds the line to run.
#[cfg_attr(not(windows), allow(dead_code))]
const LINE: &str = "DEVFORGE_LINE";

/// What `cmd` is to be given to run [`LINE`] with its output in UTF-8. A `cmd` writes in the code
/// page it found when it started, so one sets it and has another run the line. `!` puts the line
/// in only after the first has read its own, whose quotes and signs it thus never sees; `/S`
/// takes the outer quotes away again. Both programs are named in full, as `cmd` would first look
/// in the project's folder.
#[cfg_attr(not(windows), allow(dead_code))]
const UTF_8: &str = "/D /V:ON /S /C \"%SystemRoot%\\System32\\chcp.com 65001 >nul & \
    %SystemRoot%\\System32\\cmd.exe /D /V:OFF /S /C \"!DEVFORGE_LINE!\"\"";

/// The line in `arguments` when they are those of [`shell`] for `cmd`.
#[cfg_attr(not(windows), allow(dead_code))]
fn line_of<'a>(program: &OsStr, arguments: &'a [String]) -> Option<&'a str> {
    let [auto, strip, run, line] = arguments else {
        return None;
    };
    let shell = program == "cmd" && [auto, strip, run].map(String::as_str) == ["/D", "/S", "/C"];
    shell.then_some(line)
}

/// Gives `command` its `arguments`; those of [`shell`] as `cmd` reads them.
pub fn give<'a>(command: &'a mut Command, arguments: &[String]) -> &'a mut Command {
    #[cfg(windows)]
    if let Some(line) = line_of(command.get_program(), arguments) {
        command.env(LINE, line);
        return std::os::windows::process::CommandExt::raw_arg(command, UTF_8);
    }
    command.args(arguments)
}

/// Has `command` look for its program, and run, with [`search_path`], without a window.
pub fn on_search_path(command: &mut Command) -> &mut Command {
    quiet(command);
    if let Some(path) = search_path() {
        command.env("PATH", path);
    }
    command
}

/// Whether `path` holds only the system's folders.
fn is_short(path: Option<&OsStr>) -> bool {
    path.is_none_or(|path| {
        std::env::split_paths(path).all(|dir| SYSTEM.iter().any(|system| dir == Path::new(system)))
    })
}

/// `said`'s folders, then those of `own` and the usual ones it does not name.
fn joined(said: Option<&OsStr>, own: Option<&OsStr>) -> OsString {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let named = said.into_iter().chain(own).flat_map(std::env::split_paths);
    for dir in named.chain(USUAL.iter().map(PathBuf::from)) {
        if dir.is_absolute() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    std::env::join_paths(dirs).unwrap_or_else(|_| own.unwrap_or_default().to_os_string())
}

/// The `PATH` `shell` has once it has read the user's start-up files; none when it does not
/// say within `time`.
fn ask(shell: &Path, time: Duration) -> Option<OsString> {
    use std::io::Read;
    use std::process::Stdio;

    let mut child = Command::new(shell)
        .args(["-l", "-i", "-c"])
        .arg(format!(
            "echo {MARK}; /usr/bin/env | /usr/bin/grep '^PATH='; echo {MARK}"
        ))
        .env("TERM", "dumb")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let (sender, receiver) = std::sync::mpsc::channel();
    // Not joined: something the start-up files left running may keep the output open.
    std::thread::spawn(move || {
        let mut said = Vec::new();
        let mut part = [0; 4096];
        while let Ok(read @ 1..) = stdout.read(&mut part) {
            said.extend_from_slice(&part[..read]);
            if let Some(path) = answer(&String::from_utf8_lossy(&said)) {
                let _ = sender.send(path);
                return;
            }
        }
    });
    let path = receiver.recv_timeout(time).ok();
    let _ = child.kill();
    let _ = child.wait();
    path
}

/// The `PATH` in what the shell printed, once it is all there.
fn answer(said: &str) -> Option<OsString> {
    let (_, rest) = said.split_once(MARK)?;
    let (between, _) = rest.split_once(MARK)?;
    between
        .lines()
        .find_map(|line| line.strip_prefix("PATH="))
        .map(|path| path.trim_end().into())
}

/// The Git of this machine: the first on this process's `PATH`, else where installers put it.
pub fn git() -> Option<PathBuf> {
    git_on(search_path(), is_placeholder)
}

fn git_on(path: Option<&OsStr>, placeholder: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let name = if cfg!(windows) { "git.exe" } else { "git" };
    path.into_iter()
        .flat_map(std::env::split_paths)
        .map(|dir| dir.join(name))
        .chain(GIT_PLACES.iter().map(PathBuf::from))
        .find(|candidate| candidate.is_file() && !placeholder(candidate))
}

/// Whether `program` is one of macOS's placeholders for a developer tool that is not installed.
fn is_placeholder(program: &Path) -> bool {
    if !cfg!(target_os = "macos") || program.parent() != Some(Path::new("/usr/bin")) {
        return false;
    }
    let Some(name) = program.file_name() else {
        return false;
    };
    // Prints the developer folder without offering to install anything.
    let Ok(output) = Command::new("/usr/bin/xcode-select").arg("-p").output() else {
        return true;
    };
    let folder = String::from_utf8_lossy(&output.stdout).trim().to_string();
    !output.status.success() || !Path::new(&folder).join("usr/bin").join(name).is_file()
}

/// Whether `home` is a Java home. macOS's `/usr` is not one: its `java` is a placeholder.
pub fn is_java_home(home: &Path) -> bool {
    let java = if cfg!(windows) { "java.exe" } else { "java" };
    !(cfg!(target_os = "macos") && home == Path::new("/usr"))
        && home.join("bin").join(java).is_file()
}

#[cfg(test)]
#[path = "programs_test.rs"]
mod tests;
