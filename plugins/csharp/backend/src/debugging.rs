//! Debugging with netcoredbg, a debug adapter for .NET.
//!
//! `devforge-csharp debug PORT NETCOREDBG DOTNET run …` builds what `dotnet run …` would run and
//! debugs it; `… PORT NETCOREDBG tests …` runs tests as [`runner`] does and attaches to their
//! process. The IDE connects to PORT once there is something to debug.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use devforge_native::lldb;
use serde_json::{Map, Value, json};

use crate::{programs, runner};

/// The first argument, which has the plugin's program do this.
pub const COMMAND: &str = "debug";
/// The debugger's program.
pub const PROGRAM: &str = "netcoredbg";

/// The debugger of one run, and where the IDE reaches it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Debugger {
    pub port: u16,
    pub program: PathBuf,
}

/// What `dotnet run` was given.
#[derive(Debug, Default, PartialEq, Eq)]
struct Asked {
    project: Option<PathBuf>,
    configuration: Option<String>,
    arguments: Vec<String>,
}

impl Asked {
    fn read(args: &[String]) -> Self {
        let mut asked = Self::default();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--project" => asked.project = args.next().map(PathBuf::from),
                "--configuration" => asked.configuration = args.next().cloned(),
                "--" => {
                    asked.arguments = args.cloned().collect();
                    break;
                }
                _ => {}
            }
        }
        asked
    }
}

/// The project file at `path`, or the only one in the folder there, as `dotnet run` finds it.
fn project_file(path: &Path) -> Option<PathBuf> {
    if path.is_file() {
        return Some(path.to_path_buf());
    }
    let entries = std::fs::read_dir(path).ok()?;
    let mut found = entries.flatten().map(|entry| entry.path()).filter(|path| {
        let extension = path.extension().unwrap_or_default().to_string_lossy();
        extension.to_ascii_lowercase().ends_with("proj")
    });
    found.next().filter(|_| found.next().is_none())
}

/// What the project's launch settings add to `dotnet run`: arguments and variables of the first
/// profile that runs the project.
fn profile(project: &Path) -> (Vec<String>, Map<String, Value>) {
    let file = project.with_file_name("Properties/launchSettings.json");
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let settings: Value =
        serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or_default();
    let profiles = settings["profiles"].as_object();
    let profile = profiles
        .into_iter()
        .flatten()
        .filter(|(_, profile)| profile["commandName"] == "Project")
        // The first one as written: what was read is in the order of the names.
        .min_by_key(|(name, _)| text.find(&json!(name).to_string()))
        .map(|(_, profile)| profile.clone())
        .unwrap_or_default();
    let mut env = Map::new();
    if let Some(addresses) = profile["applicationUrl"].as_str() {
        env.insert("ASPNETCORE_URLS".into(), json!(addresses));
    }
    env.extend(
        profile["environmentVariables"]
            .as_object()
            .cloned()
            .unwrap_or_default(),
    );
    let arguments = words(profile["commandLineArgs"].as_str().unwrap_or_default());
    (arguments, env)
}

/// The arguments in `line`, which may be quoted.
fn words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let (mut word, mut quoted, mut any) = (String::new(), false, false);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'"') => word.extend(chars.next()),
            '"' => (quoted, any) = (!quoted, true),
            c if c.is_whitespace() && !quoted => {
                if any || !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
                any = false;
            }
            c => word.push(c),
        }
    }
    if any || !word.is_empty() {
        words.push(word);
    }
    words
}

/// Whether the tests of `chosen`, a project, a solution or a folder, are of several projects: each
/// has a process of its own, and one can be debugged.
pub fn several(chosen: &Path) -> bool {
    let is_project = chosen.extension().is_some_and(|e| {
        let extension = e.to_string_lossy().to_ascii_lowercase();
        extension.ends_with("proj")
    });
    if chosen.is_file() && is_project {
        return false;
    }
    let folder = if chosen.is_file() {
        chosen.parent().unwrap_or(chosen)
    } else {
        chosen
    };
    test_projects(folder, 0) > 1
}

/// How deep below a folder projects are looked for.
const DEPTH: usize = 6;

fn test_projects(folder: &Path, depth: usize) -> usize {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .map(|entry| {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                let skipped = name.starts_with('.')
                    || matches!(name.as_str(), "bin" | "obj" | "node_modules")
                    || depth == DEPTH;
                return if skipped {
                    0
                } else {
                    test_projects(&path, depth + 1)
                };
            }
            let tests = name.ends_with("proj")
                && std::fs::read_to_string(&path)
                    .is_ok_and(|text| text.contains("Microsoft.NET.Test.Sdk"));
            usize::from(tests)
        })
        .sum()
}

/// netcoredbg, to be spoken to through its standard streams.
fn adapter(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.arg("--interpreter=vscode"); // df-allow: forbidden-words the option of netcoredbg for this protocol
    command
}

/// `message`, with `arguments` where it is the request to begin.
fn begun(mut message: Value, how: &str, arguments: &Value) -> Value {
    if message["type"] == "request" && message["command"] == "launch" {
        message["command"] = json!(how);
        message["arguments"] = arguments.clone();
    }
    message
}

/// Debugs the process `id` for the IDE.
pub fn attach(debugger: &Debugger, id: u32) -> std::io::Result<i32> {
    let arguments = json!({ "processId": id });
    lldb::serve_with(
        debugger.port,
        adapter(&debugger.program),
        move |message| begun(message, "attach", &arguments),
        None,
    )
}

/// The value `dotnet msbuild` has for `property` of `project`.
fn built(dotnet: &str, project: &Path, configuration: Option<&str>) -> std::io::Result<Value> {
    let mut command = Command::new(dotnet);
    command.arg("msbuild").arg(project).args([
        "-nologo",
        "-getProperty:TargetPath",
        "-getProperty:RunWorkingDirectory",
    ]);
    if let Some(configuration) = configuration {
        command.arg(format!("-property:Configuration={configuration}"));
    }
    let output = command.stderr(Stdio::inherit()).output()?;
    Ok(serde_json::from_slice::<Value>(&output.stdout).unwrap_or_default()["Properties"].take())
}

fn program(debugger: &Debugger, dotnet: &str, args: &[String]) -> std::io::Result<i32> {
    let asked = Asked::read(args);
    let here = std::env::current_dir()?;
    let place = asked.project.clone().unwrap_or_else(|| here.clone());
    // Without one, `dotnet build` says what is wrong.
    let project = project_file(&place).unwrap_or(place);
    let mut build = Command::new(dotnet);
    build.arg("build").arg(&project).arg("-nologo");
    if let Some(configuration) = &asked.configuration {
        build.args(["--configuration", configuration]);
    }
    let status = build.status()?;
    if !status.success() {
        return Ok(status.code().unwrap_or(1));
    }
    let built = built(dotnet, &project, asked.configuration.as_deref())?;
    let Some(target) = built["TargetPath"].as_str().filter(|path| !path.is_empty()) else {
        return Err(std::io::Error::other(
            "the build does not say which program it made: the .NET SDK is older than 8, or the \
             project is for several frameworks",
        ));
    };
    let folder = built["RunWorkingDirectory"].as_str().unwrap_or_default();
    let (first, env) = profile(&project);
    let given = if asked.arguments.is_empty() {
        first
    } else {
        asked.arguments
    };
    let mut args = vec![target.to_string()];
    args.extend(given);
    // `dotnet` itself may be a script, as Homebrew's is.
    let host = programs::newest(Path::new(dotnet))
        .map(|(_, root)| {
            root.join(if cfg!(windows) {
                "dotnet.exe"
            } else {
                "dotnet"
            })
        })
        .filter(|host| host.is_file())
        .unwrap_or_else(|| dotnet.into());
    let arguments = json!({
        "program": host,
        "args": args,
        "cwd": here.join(folder),
        "env": env,
    });
    lldb::serve_with(
        debugger.port,
        adapter(&debugger.program),
        move |message| begun(message, "launch", &arguments),
        None,
    )
}

pub fn main(args: &[String]) -> i32 {
    let [port, debugger, dotnet, args @ ..] = args else {
        eprintln!("devforge-csharp: too few arguments");
        return 2;
    };
    let Ok(port) = port.parse() else {
        eprintln!("devforge-csharp: not a port: {port}");
        return 2;
    };
    let debugger = Debugger {
        port,
        program: debugger.into(),
    };
    if dotnet == runner::COMMAND {
        return runner::main(args, Some(&debugger));
    }
    program(&debugger, dotnet, args).unwrap_or_else(|error| {
        eprintln!("devforge-csharp: {error}");
        1
    })
}

#[cfg(test)]
#[path = "debugging_test.rs"]
mod tests;
