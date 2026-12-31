//! Confines the commands the agent runs: they write only in the project, in the system's
//! temporary folders and in the build tools' caches and, with [`Sandbox::Offline`], reach
//! nothing but this computer. macOS confines them with Seatbelt, Linux with bubblewrap; where
//! there is neither, a command that should be confined does not run at all. On Windows
//! (`ai_confined`) only writing could be confined, without the next paragraph, and only where a
//! trial shows that it holds; elsewhere nothing is, as where there is neither.
//!
//! Nor do they read the keys and passwords kept in the home folder ([`SECRETS`]): what a command
//! reads, the model may be told.
//!
//! What runs outside of the sandbox later must not come from inside of it: the repository's
//! hooks and configuration stay as they are, and Docker is out of reach, which would write
//! anywhere.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Mutex, PoisonError};

use devforge_ai::{Confinement, Sandbox};
use devforge_base::programs::shell;
use devforge_base::{Error, Result};

/// Said of a command that failed, as that may be why.
pub fn note(sandbox: Sandbox) -> &'static str {
    match sandbox {
        Sandbox::Off => "",
        Sandbox::Project if cfg!(windows) => {
            "\nCommands are confined: they can write only in the project (not to .git\\hooks and \
             .git\\config), in %TEMP% and in build caches. If this failed because of that, tell \
             the user, who can change it in the settings; do not work around it."
        }
        Sandbox::Project => {
            "\nCommands are confined: they can write only in the project (not to .git/hooks and \
             .git/config), and cannot use Docker or read \
             keys and passwords in the home folder. If this failed because of that, tell the user, \
             who can change it in the settings; do not work around it."
        }
        Sandbox::Hosts => {
            "\nCommands are confined: they can write only in the project (not to .git/hooks and \
             .git/config), reach only the hosts the user lists, through the proxy the environment \
             names, and cannot use Docker or read keys and passwords in the home folder. If this \
             failed because of that, tell the user, who can change it in the settings; do not \
             work around it."
        }
        Sandbox::Offline => {
            "\nCommands are confined: they can write only in the project (not to .git/hooks and \
             .git/config), and cannot use the network or \
             Docker or read keys and passwords in the home folder. If this failed because of that, \
             tell the user, who can change it in the settings; do not work around it."
        }
    }
}

/// Where a confined command may write, and what stays closed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Places {
    writable: Vec<PathBuf>,
    /// Closed though they lie in a writable folder.
    kept: Vec<PathBuf>,
    /// The sockets of container engines.
    engines: Vec<PathBuf>,
    /// What may not even be read.
    secret: Vec<PathBuf>,
}

/// Keys and passwords below the home folder. Not those the build tools need for their own
/// downloads (`.npmrc`, `.m2/settings.xml`), without which a build would fail.
const SECRETS: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".aws",
    ".azure",
    ".config/gcloud",
    ".config/gh",
    ".config/op",
    ".kube",
    ".docker/config.json",
    ".netrc",
    ".git-credentials",
    ".config/git/credentials",
    ".pypirc",
    ".pgpass",
    ".my.cnf",
    ".password-store",
    ".local/share/keyrings",
    ".cargo/credentials",
    ".cargo/credentials.toml",
    ".gem/credentials",
    ".vault-token",
    ".terraform.d/credentials.tfrc.json",
    "Library/Keychains",
];

/// The build tools' caches below the home folder, none of which holds programs that others run.
const CACHES: &[&str] = &[
    ".cache",
    ".cargo/git",
    ".cargo/registry",
    ".cargo/.package-cache",
    ".gradle/caches",
    ".gradle/daemon",
    ".gradle/wrapper",
    ".gradle/native",
    ".m2/repository",
    ".npm",
    ".local/share/pnpm/store",
    "go/pkg/mod",
    "go/pkg/sumdb",
    ".nuget/packages",
    "AppData/Local/go-build",
    "AppData/Local/npm-cache",
    "AppData/Local/pip/cache",
    "AppData/Local/pnpm/store",
    "Library/Caches",
    "Library/pnpm/store",
];

const ENGINES: &[&str] = &[
    ".docker/run/docker.sock",
    ".colima/default/docker.sock",
    ".orbstack/run/docker.sock",
    ".rd/docker.sock",
];

/// The repository a worktree at `root` belongs to, if `root/.git` is a file that names it and
/// the repository knows the worktree in turn: the file alone could name any folder.
fn repository_of(root: &Path) -> Option<PathBuf> {
    let link = std::fs::read_to_string(root.join(".git")).ok()?;
    let own = root.join(link.strip_prefix("gitdir:")?.trim());
    let back = std::fs::read_to_string(own.join("gitdir")).ok()?;
    let known = std::fs::canonicalize(back.trim()).ok()?;
    let common = std::fs::canonicalize(own.join("../..")).ok()?;
    let real = common.join("HEAD").is_file() && common.join("objects").is_dir();
    (real && known == std::fs::canonicalize(root.join(".git")).ok()?).then_some(common)
}

fn home() -> Option<PathBuf> {
    let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(name).map(PathBuf::from)
}

impl Places {
    /// Those for the project at `root`, with the folders `temporary` and what `home` has.
    fn new(root: &Path, temporary: &[PathBuf], home: Option<&Path>) -> Self {
        let real = |path: &Path| devforge_base::path::canonical(path).ok();
        let project = real(root).unwrap_or_else(|| root.to_path_buf());
        let mut places = Self::default();
        let git = project.join(".git");
        let repository = if git.is_dir() {
            Some(git)
        } else {
            repository_of(&project)
        };
        places.writable.push(project);
        if let Some(repository) = repository {
            places.kept.push(repository.join("hooks"));
            places.kept.push(repository.join("config"));
            places.writable.push(repository);
        }
        places
            .writable
            .extend(temporary.iter().filter_map(|p| real(p)));
        let mut engines = vec![
            PathBuf::from("/var/run/docker.sock"),
            PathBuf::from("/run/podman/podman.sock"),
        ];
        if let Some(home) = home {
            let below = |names: &[&str]| names.iter().map(|n| home.join(n)).collect::<Vec<_>>();
            places
                .writable
                .extend(below(CACHES).iter().filter_map(|p| real(p)));
            engines.extend(below(ENGINES));
            // What a link leads to: that is what is opened. Never the project itself, which
            // may lie in such a folder.
            let project = places.writable[0].clone();
            places.secret = below(SECRETS)
                .iter()
                .filter_map(|p| real(p))
                .filter(|p| !project.starts_with(p))
                .collect();
        }
        // A link and what it leads to: either may be asked for.
        for engine in engines {
            if let Some(real) = real(&engine) {
                if real != engine {
                    places.engines.push(real);
                }
                places.engines.push(engine);
            }
        }
        places.writable.dedup();
        places
    }

    #[cfg_attr(windows, allow(dead_code))]
    fn of(root: &Path) -> Self {
        let mut temporary = vec![std::env::temp_dir(), PathBuf::from("/tmp")];
        if cfg!(target_os = "macos") {
            // The user's own cache lies beside the temporary folder.
            temporary.push(std::env::temp_dir().join("../C"));
        }
        Self::new(root, &temporary, home().as_deref())
    }

    /// The Seatbelt profile; the last rule that fits wins.
    #[cfg_attr(windows, allow(dead_code))]
    fn profile(&self, sandbox: Sandbox) -> String {
        let quoted = |path: &PathBuf| {
            let text = path.display().to_string();
            format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
        };
        let each = |paths: &[PathBuf], rule: &str| -> String {
            paths
                .iter()
                .map(|path| format!(" ({rule} {})", quoted(path)))
                .collect()
        };
        let writable = each(&self.writable, "subpath");
        let mut lines = vec![
            "(version 1)".to_string(),
            "(allow default)".into(),
            "(deny file-write*)".into(),
            format!(
                "(allow file-write*{writable} (literal \"/dev/null\") (literal \"/dev/zero\") \
                 (literal \"/dev/tty\") (regex #\"^/dev/(tty|pty|fd/)\"))"
            ),
            // Other programs would do it for them.
            "(deny appleevent-send lsopen job-creation)".into(),
        ];
        if !self.kept.is_empty() {
            // The folder itself neither: moved away, it could be changed and moved back.
            let folders: Vec<PathBuf> = self
                .kept
                .iter()
                .filter_map(|kept| kept.parent().map(Path::to_path_buf))
                .collect();
            lines.push(format!(
                "(deny file-write*{}{})",
                each(&self.kept, "subpath"),
                each(&folders[..1], "literal")
            ));
        }
        if sandbox >= Sandbox::Hosts {
            let sockets: String = self
                .writable
                .iter()
                .map(|path| format!(" (remote unix-socket (subpath {}))", quoted(path)))
                .collect();
            lines.push("(deny network*)".into());
            lines.push(
                "(allow network-bind network-inbound (local ip \"localhost:*\") (local unix-socket))"
                    .into(),
            );
            lines.push(format!(
                "(allow network-outbound (remote ip \"localhost:*\"){sockets})"
            ));
        }
        if !self.engines.is_empty() {
            lines.push(format!(
                "(deny network-outbound{})",
                each(&self.engines, "literal")
            ));
        }
        if !self.secret.is_empty() {
            lines.push(format!(
                "(deny file-read* file-write*{})",
                each(&self.secret, "subpath")
            ));
        }
        lines.join("\n")
    }

    /// The arguments of bubblewrap, up to the command.
    #[cfg_attr(windows, allow(dead_code))]
    fn wrapping(&self, sandbox: Sandbox) -> Vec<String> {
        let mut arguments: Vec<String> = ["--die-with-parent", "--ro-bind", "/", "/"]
            .map(String::from)
            .to_vec();
        arguments.extend(["--dev", "/dev"].map(String::from));
        let mut bind = |how: &str, from: &Path, to: &Path| {
            arguments.push(how.into());
            arguments.push(from.display().to_string());
            arguments.push(to.display().to_string());
        };
        for path in &self.writable {
            bind("--bind", path, path);
        }
        for path in self.kept.iter().filter(|path| path.exists()) {
            bind("--ro-bind", path, path);
        }
        // Only where they are: bubblewrap cannot mount on a path that leads through a link
        // (`/var/run`), and what the link leads to is closed itself.
        let there = |path: &&PathBuf| std::fs::canonicalize(path).is_ok_and(|real| real == **path);
        for path in self.engines.iter().filter(there) {
            bind("--ro-bind-try", Path::new("/dev/null"), path);
        }
        for path in &self.secret {
            if path.is_dir() {
                arguments.push("--tmpfs".into());
                arguments.push(path.display().to_string());
            } else {
                arguments.push("--ro-bind".into());
                arguments.push("/dev/null".into());
                arguments.push(path.display().to_string());
            }
        }
        if sandbox >= Sandbox::Hosts {
            arguments.push("--unshare-net".into());
        }
        arguments.push("--".into());
        arguments
    }
}

const SEATBELT: &str = "/usr/bin/sandbox-exec";
const BUBBLEWRAP: &str = "/usr/bin/bwrap";
const ENV: &str = "/usr/bin/env";

/// What is confined of the command line `program` with `arguments`, for people to read; none
/// when it confines nothing.
pub fn confined<'a>(program: &str, arguments: &'a [String]) -> Option<&'a [String]> {
    #[cfg(windows)]
    if arguments
        .first()
        .is_some_and(|a| a == crate::ai_confined::FLAG)
    {
        return arguments.get(3..);
    }
    let from = match program {
        SEATBELT => 2,
        BUBBLEWRAP => arguments.iter().position(|a| a == "--")? + 1,
        _ => return None,
    };
    // Nor what lets it out on Linux: the program, its flag and the socket.
    #[cfg(unix)]
    let from = match arguments.get(from + 1) {
        Some(flag) if flag == crate::ai_bridge::FLAG => from + 3,
        _ => from,
    };
    // Nor the variables that name the way out.
    let from = match arguments.get(from) {
        Some(program) if program == ENV => {
            let assigned = |a: &&String| a.contains('=');
            from + 1 + arguments[from + 1..].iter().take_while(assigned).count()
        }
        _ => from,
    };
    arguments.get(from..)
}

/// Whether bubblewrap may confine as `sandbox` says: some systems have it installed and do not
/// let it, and then every command would fail. Tried once with each `wrapping`.
#[cfg_attr(windows, allow(dead_code))]
fn bubblewrap_works(wrapping: &[String]) -> bool {
    static TRIED: Mutex<BTreeMap<Vec<String>, bool>> = Mutex::new(BTreeMap::new());
    let mut tried = TRIED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(works) = tried.get(wrapping) {
        return *works;
    }
    let ran = std::process::Command::new(BUBBLEWRAP)
        .args(wrapping)
        .arg("true")
        .stdin(Stdio::null())
        .output();
    let works = match ran {
        Ok(output) => {
            let said = String::from_utf8_lossy(&output.stderr);
            if !output.status.success() {
                tracing::warn!(reason = %said.trim(), "bubblewrap cannot confine commands");
            }
            output.status.success()
        }
        Err(_) => false,
    };
    tried.insert(wrapping.to_vec(), works);
    works
}

/// Whether commands in the project at `root` can be confined on this system.
pub fn works(root: &Path) -> bool {
    #[cfg(windows)]
    return tried_on_windows(root);
    #[cfg(not(windows))]
    command(root, "true", &Sandbox::Project.into()).is_ok()
}

/// The program and arguments that run the shell's command line `line` in the project at `root`,
/// confined as `confinement` says. Errors: `ai.sandbox-unavailable`.
pub fn command(
    root: &Path,
    line: &str,
    confinement: &Confinement,
) -> Result<(String, Vec<String>)> {
    let sandbox = confinement.level;
    let (shell, shell_arguments) = shell(line);
    if sandbox == Sandbox::Off {
        return Ok((shell.into(), shell_arguments));
    }
    #[cfg(windows)]
    return if sandbox == Sandbox::Project && holds_on_windows() {
        on_windows(root, line)
    } else {
        Err(Error::new("ai.sandbox-unavailable"))
    };
    #[cfg(not(windows))]
    wrapped(root, shell, shell_arguments, confinement)
}

/// Whether what is confined here cannot change files elsewhere, tried once in a folder of our own.
#[cfg(windows)]
fn holds_on_windows() -> bool {
    use std::sync::LazyLock;

    static HOLDS: LazyLock<bool> = LazyLock::new(|| {
        let folder = std::env::temp_dir().join(format!("devforge-trial-{}", std::process::id()));
        let start = |identities: &[String], inside: &Path, line: &str| {
            let Ok(own) = std::env::current_exe() else {
                return false;
            };
            let mut trial = std::process::Command::new(own);
            devforge_base::programs::quiet(&mut trial)
                .arg(crate::ai_confined::FLAG)
                .arg(identities.join(","))
                .args([inside.as_os_str(), line.as_ref()])
                .current_dir(inside)
                .stdin(Stdio::null())
                .output()
                .is_ok_and(|output| output.status.success())
        };
        let holds = crate::ai_confined::holds(&folder, &folder.join("done"), start);
        let _ = std::fs::remove_dir_all(&folder);
        if !matches!(holds, Ok(true)) {
            tracing::warn!("this system does not keep a confined command from other files");
        }
        holds.unwrap_or(false)
    });
    *HOLDS
}

/// Whether a command that does nothing runs confined in the project at `root`: what the drive and
/// the system say of themselves is not enough to rely on. Tried until it did once.
#[cfg(windows)]
fn tried_on_windows(root: &Path) -> bool {
    use std::sync::atomic::{AtomicBool, Ordering};

    static WORKED: AtomicBool = AtomicBool::new(false);
    if !crate::ai_confined::works(root) || !holds_on_windows() {
        return false;
    }
    if WORKED.load(Ordering::Relaxed) {
        return true;
    }
    let Ok((program, arguments)) = on_windows(root, "exit 0") else {
        return false;
    };
    let mut trial = std::process::Command::new(program);
    let ran = devforge_base::programs::quiet(&mut trial)
        .args(arguments)
        .current_dir(root)
        .stdin(Stdio::null())
        .output();
    let worked = ran.is_ok_and(|output| output.status.success());
    if !worked {
        tracing::warn!("commands cannot be confined on this computer");
    }
    WORKED.store(worked, Ordering::Relaxed);
    worked
}

/// This program, which confines the command `line` in the project at `root` as Windows can.
#[cfg(windows)]
fn on_windows(root: &Path, line: &str) -> Result<(String, Vec<String>)> {
    use crate::ai_confined::{FLAG, close, identity, open};

    let prepare = || -> std::io::Result<(String, Vec<String>)> {
        let own = std::env::current_exe()?;
        let kept = std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from);
        let mut places = Places::new(root, &[], home().as_deref());
        // Not the folder all programs share, whose files others run.
        let name = identity(&places.writable[0]);
        let temporary = std::env::temp_dir().join("devforge-confined").join(name);
        std::fs::create_dir_all(&temporary)?;
        let temporary = devforge_base::path::canonical(&temporary)?;
        places.writable.push(temporary.clone());
        let identities = open(&places.writable, &kept.join("devforge").join("confined"))?;
        close(&places.writable, &places.kept)?;
        Ok((
            own.display().to_string(),
            vec![
                FLAG.into(),
                identities.join(","),
                temporary.display().to_string(),
                line.lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .collect::<Vec<_>>()
                    .join(" & "),
            ],
        ))
    };
    prepare().map_err(|error| {
        tracing::warn!(%error, "the folders could not be prepared for a confined command");
        Error::new("ai.sandbox-unavailable")
    })
}

/// The command wrapped in what confines it on this system.
#[cfg(not(windows))]
fn wrapped(
    root: &Path,
    shell: &str,
    shell_arguments: Vec<String>,
    confinement: &Confinement,
) -> Result<(String, Vec<String>)> {
    let sandbox = confinement.level;
    let (program, mut arguments) = if cfg!(target_os = "macos") {
        let profile = Places::of(root).profile(sandbox);
        (SEATBELT, vec!["-p".into(), profile])
    } else if cfg!(target_os = "linux") {
        (BUBBLEWRAP, Places::of(root).wrapping(sandbox))
    } else {
        return Err(Error::new("ai.sandbox-unavailable"));
    };
    if !Path::new(program).is_file() || (program == BUBBLEWRAP && !bubblewrap_works(&arguments)) {
        return Err(Error::new("ai.sandbox-unavailable"));
    }
    if sandbox == Sandbox::Hosts {
        let port = crate::ai_gateway::port(&confinement.hosts)?;
        #[cfg(target_os = "linux")]
        {
            let unavailable = |_| Error::new("ai.sandbox-unavailable");
            let own = std::env::current_exe().map_err(unavailable)?;
            let door = crate::ai_bridge::door(port).map_err(unavailable)?;
            arguments.extend([
                own.display().to_string(),
                crate::ai_bridge::FLAG.into(),
                door.display().to_string(),
            ]);
        }
        #[cfg(not(target_os = "linux"))]
        {
            arguments.push(ENV.into());
            arguments.extend(
                crate::ai_gateway::variables(port)
                    .into_iter()
                    .map(|(name, value)| format!("{name}={value}")),
            );
        }
    }
    arguments.push(shell.into());
    arguments.extend(shell_arguments);
    Ok((program.into(), arguments))
}

#[cfg(test)]
#[path = "ai_sandbox_test.rs"]
mod tests;
