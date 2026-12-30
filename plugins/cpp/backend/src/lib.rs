//! The C and C++ plugin's own code: how the IDE starts clangd, the language server, and runs,
//! tests and debugs programs built with CMake, or of a single file (see [`run`]). All tools are
//! the user's.

pub mod project;
pub mod run;
pub mod runner;
pub mod sdks;
mod server;
pub mod source;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use devforge_base::{Error, Result};
use devforge_fetched::{Managed, Servers};
use devforge_native::chosen::{asked, chosen, detected};
use devforge_native::lldb;
use devforge_native::programs::{self, variable};
use devforge_native::sdk::{self, REGISTRY, REGISTRY_TIMEOUT};
use devforge_process_sdk::{Cx, Host, Plugin, SERVICE_NOTE, SETTINGS_CHANGED};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::sdks::KIND;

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
/// The implementation that provides the compilers to the toolchains plugin.
const SDK: &str = "sdk";

#[derive(Debug, Default)]
struct State {
    /// The projects whose language server is wanted.
    projects: BTreeSet<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct CppPlugin {
    state: Arc<Mutex<State>>,
    /// clangd, got when there is none.
    servers: Servers,
}

impl Default for CppPlugin {
    fn default() -> Self {
        Self {
            state: Arc::default(),
            servers: Servers::new(SERVER, "missing.clangd"),
        }
    }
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

/// The SDK the project at `project` uses, as the toolchains plugin says: its own, else the
/// default; null for none.
fn sdk(host: &Host, project: &Path) -> Value {
    let ask = |method: &str, args: Value| {
        host.call_service(REGISTRY, method, args, REGISTRY_TIMEOUT)
            .unwrap_or_default()
    };
    let own = ask("bound", json!({ "project": project, "kind": KIND }));
    if own.is_null() {
        return ask("default", json!({ "kind": KIND }));
    }
    own
}

/// The project of a note of the toolchains plugin that says it uses another SDK.
fn another_sdk(event: &Value) -> Option<PathBuf> {
    let data = &event["data"];
    let project = data["project"].as_str().filter(|_| data["kind"] == KIND)?;
    Some(project.into())
}

fn clangd(host: &Host, sdk: &Value) -> Result<Option<PathBuf>> {
    if let Some(own) = sdk::program(sdk, SERVER) {
        return Ok(Some(own));
    }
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
        OWN_SERVER => (
            SERVER,
            clangds().into_iter().chain(server::here(&data())).collect(),
        ),
        OWN_CMAKE => ("cmake", programs::all("cmake", &cmake_folders(), &variable)),
        _ => ("lldb-dap", lldb::all(&variable)),
    };
    let mut answer = detected(&found, asked(args).and_then(|path| chosen(&path, &[name])));
    // Without clangd it is got once the user agrees.
    answer["downloads"] = json!(name == SERVER);
    answer
}

/// Compilers need what the system brings for them: the package manager of the system installs it.
const PACKAGES: Managed = Managed {
    brew: &["llvm", "gcc"],
    brew_with: &["cmake"],
    winget: &[("LLVM.LLVM", "")],
    apt: &["clang", "lldb", "cmake", "make"],
    dnf: &["clang", "lldb", "cmake", "make"],
    pacman: &["clang", "lldb", "cmake", "make"],
};

/// The folder the IDE gave the plugin for its files.
fn data() -> PathBuf {
    let data = std::env::var_os("DEVFORGE_PLUGIN_DATA").map(PathBuf::from);
    data.unwrap_or_else(std::env::temp_dir)
}

impl CppPlugin {
    pub fn new() -> Self {
        Self::default()
    }

    /// How to start clangd for the project at `root`, or that it starts later. It finds
    /// `compile_commands.json` in the folder `build` by itself.
    fn launch_server(&self, host: &Host, root: &Path) -> Result<Value> {
        lock(&self.state).projects.insert(root.to_path_buf());
        self.servers.used(root);
        let own = sdk(host, root);
        if let Some(program) = clangd(host, &own)? {
            // It asks these compilers where their headers are.
            let compilers: Vec<String> = ["cc", "cxx"]
                .iter()
                .filter_map(|name| sdk::program(&own, name))
                .map(|path| path.display().to_string())
                .collect();
            let args: Vec<String> = (!compilers.is_empty())
                .then(|| format!("--query-driver={}", compilers.join(",")))
                .into_iter()
                .collect();
            return Ok(json!({ "command": program, "args": args }));
        }
        if let Some(program) = server::here(&data()) {
            return Ok(json!({ "command": program }));
        }
        match server::package(std::env::consts::OS, std::env::consts::ARCH) {
            Some(package) => self.servers.launch(host, root, move |host, wanted| {
                package.fetch(host, &data(), wanted).map(drop)
            }),
            None => Ok(json!({ "missing": "missing.clangd" })),
        }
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
        let sdk = sdk(host, &project);
        let compilers = sdk::program(&sdk, "cc").zip(sdk::program(&sdk, "cxx"));
        let compilers = compilers.as_ref();
        let programs = run::Programs {
            compilers: compilers.map(|(cc, cxx)| (cc.as_path(), cxx.as_path())),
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

    /// Another clangd is chosen: what uses or waits for it starts.
    fn again(&self, host: &Host) {
        self.servers.restart(host);
    }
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
            (PROGRAM | TEST, "sdk") => {
                let args: RunArgs = parse(args)?;
                let target = args.configuration.options["target"].as_str();
                if implementation == PROGRAM && target.is_none_or(|t| t.trim().is_empty()) {
                    // A file is compiled by itself.
                    let own = sdk(host, &args.project);
                    let c = run::is_c_file(&args.configuration.options);
                    let has = sdk::program(&own, if c { "cc" } else { "cxx" }).is_some()
                        || runner::has_compiler(c);
                    return if has {
                        Ok(Value::Null)
                    } else {
                        Err(Error::new("cpp.compiler-missing"))
                    };
                }
                // Chosen in the settings of this plugin, not among the SDKs.
                cmake(host)
                    .map(|_| Value::Null)
                    .map_err(|error| error.with("sdk", ""))
            }
            (PROGRAM | TEST, "launch") => Self::start(host, implementation, parse(args)?, false),
            (PROGRAM | TEST, "debug") => Self::start(host, implementation, parse(args)?, true),
            (SETTINGS, "detect") => Ok(detect(&args)),
            (SDK, "detect") => Ok(sdk::answer(KIND, &sdks::all(&variable), &sdks::describe)),
            (SDK, "remoteOptions" | "listRemote" | "resolve") => {
                PACKAGES.answer(method, &args).unwrap_or(Ok(Value::Null))
            }
            (SDK, "requirements") => {
                // Nothing says which compiler; without a default CMake takes the first.
                let default = host.call_service(
                    REGISTRY,
                    "default",
                    json!({ "kind": KIND }),
                    REGISTRY_TIMEOUT,
                );
                let first = || sdks::all(&variable).into_iter().next();
                let own = devforge_native::wanted::own(
                    &default.unwrap_or_default(),
                    first().map(|(_, program)| program),
                    &sdks::describe,
                );
                Ok(json!({ "requirements": [], "own": own }))
            }
            (SDK, "verify") => {
                let dir = args["dir"].as_str().unwrap_or_default();
                let sdk = sdks::within_folder(Path::new(dir)).and_then(|cc| sdks::describe(&cc));
                let sdk =
                    sdk.ok_or_else(|| Error::new("native.program-not-found").with("path", dir))?;
                Ok(json!({ "toolchain": sdk.toolchain(KIND, "") }))
            }
            (DEBUGGER, "adapter") => Ok(lldb::reached(&args["arguments"])),
            (TEST, "folder") => Ok(run::produce_folder(&parse(args)?).unwrap_or(Value::Null)),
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
        if self.servers.event(cx, topic, &event, server::NAME) {
            return;
        }
        match topic {
            SERVICE_NOTE => {
                let project = another_sdk(&event);
                if let Some(project) =
                    project.filter(|project| lock(&self.state).projects.contains(project))
                {
                    let args = json!({ "project": project, "server": SERVER });
                    told(cx.request("language/start", args).map(drop));
                }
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
