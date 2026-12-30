//! The end of a link the core is at: `devforge-server`. It serves one window and ends with its
//! input, so nothing stays behind on that computer when the connection is lost; what was not
//! saved is kept as when the application is killed.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use devforge_base::{Error, Result};
use devforge_settings::MemorySecretStore;

use super::link::{self, Errand, FileAsked, FileHead, Hello, Kind, Ready, Start};
use super::visit::Door;
use crate::projects::{ProjectInfo, Shell};
use crate::startup::{self, Folders};
use crate::{Bridge, Core, Outbound};

/// The label of the one window there is.
const WINDOW: &str = "project-1";

/// Where frames go; several threads tell the window something.
#[derive(Clone)]
struct Line(Arc<Mutex<Box<dyn Write + Send>>>);

impl std::fmt::Debug for Line {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Line")
    }
}

impl Line {
    fn lock(&self) -> MutexGuard<'_, Box<dyn Write + Send>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn send(&self, kind: Kind, content: &[u8]) -> Result<()> {
        link::write(&mut *self.lock(), kind, content)
    }

    fn json(&self, kind: Kind, content: &impl serde::Serialize) -> Result<()> {
        link::write_json(&mut *self.lock(), kind, content)
    }
}

/// The windowing system of a computer nobody sits at: what it can, the window's computer does.
#[derive(Debug)]
struct Far {
    project: PathBuf,
    line: Line,
    /// Where a sign-in in the browser at the window comes back to.
    door: Arc<Door>,
}

impl Shell for Far {
    fn pick_folder(&self) -> Option<PathBuf> {
        None
    }

    fn pick_file(&self, _directory: Option<&Path>) -> Option<PathBuf> {
        None
    }

    fn save_file(&self, _name: &str) -> Option<PathBuf> {
        None
    }

    fn show_project(&self, project: &ProjectInfo) -> Result<()> {
        if Path::new(&project.path) == self.project {
            return Ok(());
        }
        let path = project.path.clone();
        self.line.json(Kind::Errand, &Errand::OpenProject { path })
    }

    fn project_of(&self, window: &str) -> Option<PathBuf> {
        (window == WINDOW).then(|| self.project.clone())
    }

    fn close_window(&self, _window: &str) -> Result<()> {
        self.line.json(Kind::Errand, &Errand::CloseWindow)
    }

    fn quit(&self) {
        // Without a line there is nothing left to quit.
        let _ = self.line.json(Kind::Errand, &Errand::Quit);
    }

    fn zoom(&self, zoom: crate::zoom::Zoom) -> Option<Result<()>> {
        Some(self.line.json(Kind::Errand, &Errand::Zoom { zoom }))
    }

    fn open_url(&self, url: &str) -> Result<()> {
        let url = url.to_string();
        self.line.json(Kind::Errand, &Errand::OpenUrl { url })
    }

    fn open_sign_in(&self, url: &str, port: u16) -> Result<()> {
        let url = url.to_string();
        let errand = Errand::SignIn { url, port };
        let ask = || self.line.json(Kind::Errand, &errand);
        self.door.open(port, ask)
    }

    fn notify(&self, _window: &str, title: &str, body: &str) -> Result<()> {
        let (title, body) = (title.to_string(), body.to_string());
        self.line
            .json(Kind::Errand, &Errand::Notify { title, body })
    }

    fn reveal(&self, _path: &Path) -> Result<()> {
        Err(Error::new("remote.unavailable"))
    }

    fn trash(&self, paths: &[PathBuf]) -> Result<()> {
        trash::delete_all(paths)
            .map_err(|e| Error::new("file.trash-failed").with("reason", e.to_string()))
    }
}

/// `path` as the window named it: `~` is the home folder there.
fn folder(path: &str, home: Option<&Path>) -> PathBuf {
    match (path.strip_prefix('~'), home) {
        (Some(""), Some(home)) => home.to_path_buf(),
        (Some(rest), Some(home)) if rest.starts_with('/') => {
            home.join(rest.trim_start_matches('/'))
        }
        _ => PathBuf::from(path),
    }
}

/// Writes what the user has on the other computer, where there is nothing yet.
fn settle(folders: &Folders, start: &Start) {
    let Some(config) = folders.config.as_ref().map(|dir| dir.join("devforge")) else {
        return;
    };
    for (name, content) in [
        ("settings.json", &start.settings),
        ("keymap.json", &start.keymap),
    ] {
        let file = config.join(name);
        if let Some(content) = content
            && !file.exists()
            && let Err(error) =
                std::fs::create_dir_all(&config).and_then(|()| std::fs::write(&file, content))
        {
            tracing::warn!(%error, name, "the user's settings were not taken over");
        }
    }
}

fn open(
    folders: &Folders,
    start: &Start,
    line: &Line,
    door: &Arc<Door>,
) -> Result<(Arc<Core>, ProjectInfo)> {
    let asked = folder(&start.path, folders.home.as_deref());
    let missing = || Error::new("project.not-found").with("path", start.path.as_str());
    let project = devforge_base::path::canonical(&asked).map_err(|_| missing())?;
    settle(folders, start);
    crate::menus::set_client_os(&start.os);
    let shell = Arc::new(Far {
        project: project.clone(),
        line: line.clone(),
        door: Arc::clone(door),
    });
    let core = startup::start_core(
        folders,
        startup::Application {
            version: env!("CARGO_PKG_VERSION"),
            locales: vec![start.locale.clone()],
            brief: false,
        },
        startup::open_store(folders)?,
        shell,
        // There is no keyring to unlock where nobody sits.
        Arc::new(MemorySecretStore::new()),
    )?;
    let info = core.projects().open(&project)?;
    Ok((Arc::new(core), info))
}

/// Serves the window at the other end of `from` and `to` until `from` ends.
pub fn serve(
    folders: &Folders,
    mut from: impl Read,
    to: impl Write + Send + 'static,
) -> Result<()> {
    let line = Line(Arc::new(Mutex::new(Box::new(to))));
    line.lock()
        .write_all(link::MARK)
        .map_err(|e| Error::new("remote.link").with("reason", e.to_string()))?;
    line.json(
        Kind::Greeting,
        &Hello {
            link: link::VERSION,
            version: env!("CARGO_PKG_VERSION").to_string(),
        },
    )?;
    // A window of another version leaves without a word.
    let Some((Kind::Greeting, start)) = link::read(&mut from)? else {
        return Ok(());
    };
    let door = Arc::new(Door::default());
    let core = match open(folders, &link::parse(&start)?, &line, &door) {
        Ok((core, project)) => {
            line.json(Kind::Greeting, &Ready::Project(project))?;
            core
        }
        Err(error) => return line.json(Kind::Greeting, &Ready::Failed(error)),
    };
    let sessions = Arc::clone(&core);
    let bridge = Bridge::new(Arc::new(move |window, endpoint| {
        sessions.session(window, endpoint)
    }));
    let menu = {
        let (menus, line) = (Arc::clone(core.menus()), line.clone());
        move || {
            // The line's end is told by its input.
            let _ = line.json(Kind::Menu, &menus.main_menu(WINDOW));
        }
    };
    menu();
    core.menus().observe(menu);
    let served = answer(&core, &bridge, &line, &door, &mut from);
    core.hot_exit().flush();
    bridge.disconnect(WINDOW);
    core.window_closed(WINDOW);
    core.exiting();
    served
}

fn answer(
    core: &Arc<Core>,
    bridge: &Bridge,
    line: &Line,
    door: &Arc<Door>,
    from: &mut impl Read,
) -> Result<()> {
    while let Some((kind, content)) = link::read(from)? {
        match kind {
            Kind::Connect => {
                let line = line.clone();
                bridge.connect(WINDOW, move |outbound| {
                    match outbound {
                        Outbound::Json(text) => line.send(Kind::Message, text.as_bytes()),
                        Outbound::Bytes(bytes) => line.send(Kind::Bytes, &bytes),
                    }
                    .is_ok()
                })?;
            }
            Kind::Message => {
                if let Err(error) = bridge.send(WINDOW, &String::from_utf8_lossy(&content)) {
                    tracing::warn!(code = error.code(), %error, "a message was not understood");
                }
            }
            Kind::File => {
                let asked: FileAsked = link::parse(&content)?;
                let (core, line) = (Arc::clone(core), line.clone());
                std::thread::spawn(move || {
                    let found = core
                        .plugin_files()
                        .resolve(&asked.path)
                        .ok()
                        .and_then(|served| Some((std::fs::read(&served.file).ok()?, served)));
                    let (content, served) = found.unzip();
                    let head = FileHead {
                        id: asked.id,
                        mime: served.as_ref().map(|served| served.mime.to_string()),
                        policy: served.and_then(|served| served.policy.map(str::to_string)),
                    };
                    let sent = link::file_frame(&head, &content.unwrap_or_default())
                        .and_then(|frame| line.send(Kind::File, &frame));
                    if let Err(error) = sent {
                        tracing::warn!(%error, "a plugin's file was not sent");
                    }
                });
            }
            Kind::Menu => {
                let id = String::from_utf8_lossy(&content).into_owned();
                let core = Arc::clone(core);
                // Commands may block; the line does not wait for them.
                std::thread::spawn(move || {
                    if let Err(error) = core.menus().run_native(WINDOW, &id) {
                        tracing::warn!(code = error.code(), %error, action = id, "a menu action failed");
                    }
                });
            }
            Kind::Visit => {
                let visit = link::parse(&content)?;
                let (door, line) = (Arc::clone(door), line.clone());
                std::thread::spawn(move || {
                    if let Some(answer) = door.hear(visit) {
                        let _ = line.json(Kind::Visit, &answer);
                    }
                });
            }
            Kind::Greeting | Kind::Bytes | Kind::Errand => {}
        }
    }
    Ok(())
}

/// The folders of a core that keeps everything in `home`.
fn folders_in(home: Option<PathBuf>, user: Option<PathBuf>, resources: Option<PathBuf>) -> Folders {
    Folders {
        config: home.clone(),
        data: home.clone(),
        cache: home.map(|home| home.join("cache")),
        home: user,
        resources,
    }
}

/// Runs `devforge-server`: `devforge-server [--resources <folder>] [--home <folder>]`. The
/// resources are the folder with `plugins` in it, beside the program unless told; everything
/// it keeps goes to `~/.devforge/server`, or the folder told. `devforge-server agent …` gives the
/// agent a task instead ([`crate::ai_command`]).
pub fn main() -> std::process::ExitCode {
    #[cfg(unix)]
    if let Some(code) = crate::ai_bridge::main() {
        return code.into();
    }
    #[cfg(windows)]
    if let Some(code) = crate::ai_confined::main() {
        std::process::exit(code);
    }
    let words: Vec<String> = std::env::args().skip(1).collect();
    let user =
        std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.to_path_buf()));
    let (mut home, mut resources) = (
        user.as_ref()
            .map(|user| user.join(".devforge").join("server")),
        beside,
    );
    if words
        .first()
        .is_some_and(|word| word == crate::ai_command::NAME)
    {
        let place = || crate::ai_command::Place {
            folders: folders_in(home, user, resources),
            // As below: what is signed in to is the environment's to say.
            secrets: Arc::new(MemorySecretStore::new()),
            version: env!("CARGO_PKG_VERSION").to_string(),
            own: true,
        };
        return crate::ai_command::main(place, &words[1..]);
    }
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match (arg.to_str(), args.next()) {
            (Some("--version"), None) => {
                println!("{}", env!("CARGO_PKG_VERSION"));
                return std::process::ExitCode::SUCCESS;
            }
            (Some("--home"), Some(value)) => home = Some(value.into()),
            (Some("--resources"), Some(value)) => resources = Some(value.into()),
            _ => {
                eprintln!(
                    "devforge-server [--version] [--resources <folder>] [--home <folder>]\n\
                     devforge-server agent --help"
                );
                return std::process::ExitCode::from(2);
            }
        }
    }
    let _log = devforge_log::init(&devforge_log::LogConfig {
        directory: home.as_ref().map(|home| home.join("logs")),
        stderr: false,
        ..devforge_log::LogConfig::default()
    });
    std::thread::spawn(devforge_base::programs::search_path);
    let folders = folders_in(home, user, resources);
    match serve(&folders, std::io::stdin().lock(), std::io::stdout()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("devforge-server: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
#[path = "server_test.rs"]
mod tests;
