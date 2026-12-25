//! The C and C++ plugin's own code: how the IDE starts clangd, the language server, and runs,
//! tests and debugs programs built with CMake, or of a single file (see [`run`]). All tools are
//! the user's.

pub mod project;
pub mod run;
pub mod runner;
pub mod source;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use devforge_base::{Error, Result};
use devforge_native::chosen::{asked, chosen, detected};
use devforge_native::lldb;
use devforge_native::programs::{self, variable};
use devforge_process_sdk::{Cx, Host, NOTICE_DISMISSED, PROJECT_OPENED, Plugin, SETTINGS_CHANGED};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// The language server's id in the manifest, and its implementation's.
const SERVER: &str = "clangd";
const SERVER_CODE: &str = "server";
/// The implementations of the run configuration types and the debug adapter.
const PROGRAM: &str = "program";
const TEST: &str = "test";
const DEBUGGER: &str = "debugger";
/// The settings that name the user's own programs.
const OWN_SERVER: &str = "cpp.clangd";
const OWN_CMAKE: &str = "cpp.cmake";
const OWN_LLDB: &str = "cpp.lldb";
/// The implementation that finds the programs the settings name.
const SETTINGS: &str = "settings";
/// The notice that clangd is missing.
const MISSING: &str = "missing-clangd";

#[derive(Debug, Default)]
struct State {
    /// The project each window shows.
    windows: BTreeMap<String, PathBuf>,
    /// The projects whose language server is wanted.
    projects: BTreeSet<PathBuf>,
    /// Those of them that have none.
    missing: BTreeSet<PathBuf>,
    /// Whether the user was told and does not want to hear it again, until the IDE starts next.
    refused: bool,
}

#[derive(Debug, Clone, Default)]
pub struct CppPlugin {
    state: Arc<Mutex<State>>,
}

#[derive(Debug, Deserialize)]
struct RunArgs {
    project: PathBuf,
    configuration: Configuration,
    /// The ids of the only tests to run.
    #[serde(default)]
    tests: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct Configuration {
    options: Value,
}

#[derive(Debug, Deserialize)]
struct SourceArgs {
    project: PathBuf,
    path: PathBuf,
    text: String,
    #[serde(default)]
    line: usize,
}

fn parse<T: DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))
}

fn setting(host: &Host, key: &str) -> String {
    let value = host.setting(key).ok().flatten();
    let text = value.as_ref().and_then(Value::as_str);
    text.unwrap_or_default().trim().to_string()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn told(outcome: Result<()>) {
    if let Err(error) = outcome {
        eprintln!("devforge-cpp: {error}");
    }
}

fn clangd(host: &Host) -> Result<Option<PathBuf>> {
    if let Some(own) = programs::own(SERVER, &setting(host, OWN_SERVER))? {
        return Ok(Some(own));
    }
    Ok(clangds().into_iter().next())
}

/// Every clangd of this computer, the one used first.
fn clangds() -> Vec<PathBuf> {
    let mut all = programs::all(SERVER, &programs::llvm_folders(), &variable);
    // Without Xcode's tools that of macOS only offers to install them.
    all.retain(|path| !(cfg!(target_os = "macos") && path.starts_with("/usr/bin")));
    let of_xcode = programs::of_xcode(SERVER).filter(|path| !all.contains(path));
    all.extend(of_xcode);
    all
}

/// Where installers put CMake.
fn cmake_folders() -> Vec<PathBuf> {
    if cfg!(windows) {
        vec!["C:\\Program Files\\CMake\\bin".into()]
    } else {
        vec![
            "/opt/homebrew/bin".into(),
            "/usr/local/bin".into(),
            "/Applications/CMake.app/Contents/bin".into(),
        ]
    }
}

fn cmake(host: &Host) -> Result<PathBuf> {
    let own = setting(host, OWN_CMAKE);
    programs::find("cmake", &own, &cmake_folders(), &variable)?
        .ok_or_else(|| Error::new("cpp.cmake-missing"))
}

/// What there is for the setting `args` asks about.
fn detect(args: &Value) -> Value {
    let (name, found) = match args["key"].as_str().unwrap_or_default() {
        OWN_SERVER => (SERVER, clangds()),
        OWN_CMAKE => ("cmake", programs::all("cmake", &cmake_folders(), &variable)),
        _ => ("lldb-dap", lldb::all(&variable)),
    };
    detected(&found, asked(args).and_then(|path| chosen(&path, &[name])))
}

impl CppPlugin {
    pub fn new() -> Self {
        Self::default()
    }

    /// How to start clangd for the project at `root`, or that it starts later. It finds
    /// `compile_commands.json` in the folder `build` by itself.
    fn launch_server(&self, host: &Host, root: &Path) -> Result<Value> {
        lock(&self.state).projects.insert(root.to_path_buf());
        if let Some(program) = clangd(host)? {
            return Ok(json!({ "command": program }));
        }
        let windows = {
            let mut state = lock(&self.state);
            state.missing.insert(root.to_path_buf());
            if state.refused {
                Vec::new()
            } else {
                showing(&state, root)
            }
        };
        for window in windows {
            told(tell(host, &window));
        }
        Ok(json!({ "waiting": true }))
    }

    /// How to run or debug a program or tests.
    fn start(host: &Host, implementation: &str, args: RunArgs, debug: bool) -> Result<Value> {
        let RunArgs {
            project,
            configuration: Configuration { options },
            tests,
        } = args;
        let own = std::env::current_exe()
            .map_err(|e| Error::new("native.io").with("reason", e.to_string()))?;
        let lldb = debug
            .then(|| lldb::find(&setting(host, OWN_LLDB), &variable))
            .transpose()?;
        let programs = run::Programs {
            cmake: &|| cmake(host),
            own: &own,
            lldb: lldb.as_deref(),
        };
        if implementation == PROGRAM {
            run::program(&project, &parse(options)?, &programs)
        } else {
            run::tests(&project, &parse(options)?, &tests, &programs)
        }
    }

    fn clear(&self, host: &Host) {
        let windows: Vec<String> = lock(&self.state).windows.keys().cloned().collect();
        for window in windows {
            told(host.clear_notice(&window, MISSING));
        }
    }

    /// Another clangd is chosen: what uses or waits for it starts.
    fn again(&self, host: &Host) {
        self.clear(host);
        let projects = {
            let mut state = lock(&self.state);
            state.missing.clear();
            state.projects.clone()
        };
        for project in projects {
            let args = json!({ "project": project, "server": SERVER });
            told(host.request("language/start", args).map(drop));
        }
    }

    /// `window` shows `project` now, or shows it anew.
    fn opened(&self, host: &Host, window: &str, project: &Path) {
        let (changed, missing) = {
            let mut state = lock(&self.state);
            let before = state.windows.insert(window.into(), project.to_path_buf());
            let missing = !state.refused && state.missing.contains(project);
            (before.is_some_and(|before| before != project), missing)
        };
        if missing {
            told(tell(host, window));
        } else if changed {
            told(host.clear_notice(window, MISSING));
        }
    }
}

/// The windows that show `project`.
fn showing(state: &State, project: &Path) -> Vec<String> {
    state
        .windows
        .iter()
        .filter(|(_, shown)| shown.as_path() == project)
        .map(|(window, _)| window.clone())
        .collect()
}

/// Tells `window` that there is no clangd.
fn tell(host: &Host, window: &str) -> Result<()> {
    let notice = json!({ "id": MISSING, "tone": "info", "message": "missing.clangd" });
    host.notice(window, notice)
}

impl Plugin for CppPlugin {
    fn call_extension(
        &self,
        host: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            (SERVER_CODE, "launch") => {
                let project = args["project"].as_str().unwrap_or_default();
                self.launch_server(host, Path::new(project))
            }
            (PROGRAM | TEST, "launch") => Self::start(host, implementation, parse(args)?, false),
            (PROGRAM | TEST, "debug") => Self::start(host, implementation, parse(args)?, true),
            (SETTINGS, "detect") => Ok(detect(&args)),
            (DEBUGGER, "adapter") => Ok(lldb::reached(&args["arguments"])),
            (TEST, "locate") => run::locate(&args["location"]),
            (PROGRAM | TEST, "produce" | "places") => {
                let SourceArgs {
                    project,
                    path,
                    text,
                    line,
                } = parse(args)?;
                Ok(match (implementation, method) {
                    (PROGRAM, "produce") => json!(run::produce_program(&project, &path, &text)),
                    (PROGRAM, _) => json!({ "places": run::program_places(&path, &text) }),
                    (_, "produce") => json!(run::produce_test(&project, &path, &text, line)),
                    _ => json!({ "places": run::test_places(&project, &path, &text) }),
                })
            }
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }

    fn event(&self, cx: &Cx, topic: &str, event: Value) {
        let text = |key: &str| event.get(key).and_then(Value::as_str).unwrap_or_default();
        match topic {
            PROJECT_OPENED => self.opened(cx, text("window"), Path::new(text("project"))),
            NOTICE_DISMISSED if text("id") == MISSING => {
                lock(&self.state).refused = true;
                self.clear(cx);
            }
            SETTINGS_CHANGED => {
                let keys = event["keys"].as_array();
                if keys.is_some_and(|keys| keys.iter().any(|key| key == OWN_SERVER)) {
                    self.again(cx);
                }
            }
            _ => {}
        }
    }
}
