//! How the IDE runs, tests and debugs C and C++ programs.

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_native::lldb;
use devforge_native::programs::variables;
use devforge_process_sdk::test_folder::TestFolder;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::project::{self, BUILD, below};
use crate::runner::{COMMAND, Cmake, Debugger, JOB, Job, Run, What, location};
use crate::source;

/// The build type unless told otherwise.
const DEBUG: &str = "Debug";

/// How CMake builds, for every configuration.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CmakeOptions {
    /// The folder of the main `CMakeLists.txt`.
    pub folder: String,
    /// From there.
    pub build_folder: String,
    pub build_type: String,
    pub configure: Vec<String>,
}

/// The options of a configuration that runs a program.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProgramOptions {
    #[serde(flatten)]
    pub cmake: CmakeOptions,
    pub target: String,
    /// A file to compile by itself, when there is no target.
    pub file: String,
    pub compiler_flags: Vec<String>,
    pub arguments: Vec<String>,
    pub working_directory: String,
    pub environment: Vec<String>,
}

/// The options of a configuration that runs tests.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TestOptions {
    #[serde(flatten)]
    pub cmake: CmakeOptions,
    pub test: String,
    pub arguments: Vec<String>,
    pub environment: Vec<String>,
}

/// What is asked for when it is needed: a single file needs no CMake.
#[derive(Clone, Copy)]
pub struct Programs<'a> {
    pub cmake: &'a dyn Fn() -> Result<PathBuf>,
    /// This plugin's own.
    pub own: &'a Path,
    /// LLDB's adapter, to debug.
    pub lldb: Option<&'a Path>,
    /// The compilers for C and C++ chosen for the project.
    pub compilers: Option<(&'a Path, &'a Path)>,
}

impl std::fmt::Debug for Programs<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Programs")
            .field("own", &self.own)
            .field("lldb", &self.lldb)
            .finish_non_exhaustive()
    }
}

fn filled(entries: &[String]) -> Vec<String> {
    let entries = entries.iter().filter(|e| !e.trim().is_empty());
    entries.cloned().collect()
}

fn or<'a>(text: &'a str, other: &'a str) -> &'a str {
    match text.trim() {
        "" => other,
        text => text,
    }
}

fn cmake(project: &Path, options: &CmakeOptions, programs: &Programs<'_>) -> Result<Cmake> {
    let folder = below(project, &options.folder);
    Ok(Cmake {
        program: (programs.cmake)()?,
        build: folder.join(or(&options.build_folder, BUILD)),
        folder,
        kind: or(&options.build_type, DEBUG).into(),
        options: filled(&options.configure),
        compiler: programs.compilers.map(|(cc, _)| cc.to_path_buf()),
    })
}

/// How the IDE starts this plugin's program to do `what`, and debugs it if LLDB is there.
fn working(
    project: &Path,
    what: What,
    environment: &[String],
    programs: &Programs<'_>,
) -> Result<Value> {
    let port = programs.lldb.map(|_| lldb::free_port()).transpose()?;
    let debugger = programs.lldb.zip(port).map(|(lldb, port)| Debugger {
        lldb: lldb.to_path_buf(),
        port,
    });
    let mut env = variables(environment, None)?;
    if let Some((cc, cxx)) = programs.compilers {
        // As CMake takes them; the configuration may name others.
        env.entry("CC").or_insert_with(|| json!(cc));
        env.entry("CXX").or_insert_with(|| json!(cxx));
    }
    let text = serde_json::to_string(&Job { what, debugger })
        .map_err(|e| Error::new("native.io").with("reason", e.to_string()))?;
    env.insert(JOB.into(), json!(text));
    let launch = json!({
        "command": programs.own,
        "args": [COMMAND],
        "env": env,
        "cwd": project,
    });
    Ok(match port {
        Some(port) => lldb::answer(port, &launch),
        None => launch,
    })
}

/// How the IDE runs or debugs a program.
pub fn program(project: &Path, options: &ProgramOptions, programs: &Programs<'_>) -> Result<Value> {
    let run = Run {
        args: options.arguments.clone(),
        cwd: below(project, &options.working_directory),
    };
    let what = match (options.target.trim(), options.file.trim()) {
        ("", "") => return Err(Error::new("cpp.no-target")),
        ("", file) => What::File {
            file: project.join(file),
            flags: filled(&options.compiler_flags),
            run,
        },
        (target, _) => What::Target {
            cmake: cmake(project, &options.cmake, programs)?,
            target: target.into(),
            run,
        },
    };
    working(project, what, &options.environment, programs)
}

/// Whether the file a configuration with `options` compiles is C.
pub fn is_c_file(options: &Value) -> bool {
    project::is_c(Path::new(options["file"].as_str().unwrap_or_default()))
}

/// How the IDE runs or debugs tests: those with the ids `only`, else those of the configuration.
pub fn tests(
    project: &Path,
    options: &TestOptions,
    only: &[String],
    programs: &Programs<'_>,
) -> Result<Value> {
    let names = match (only, options.test.trim()) {
        ([], "") => Vec::new(),
        ([], test) => vec![test.to_string()],
        (only, _) => only.to_vec(),
    };
    if programs.lldb.is_some() && names.len() != 1 {
        return Err(Error::new("cpp.debug-one-test"));
    }
    let what = What::Tests {
        cmake: cmake(project, &options.cmake, programs)?,
        names,
        flags: filled(&options.arguments),
    };
    working(project, what, &options.environment, programs)
}

/// `path` from `base`, with `/`.
fn relative(base: &Path, path: &Path) -> Option<String> {
    let inner = path.strip_prefix(base).ok()?;
    Some(inner.to_string_lossy().replace('\\', "/"))
}

fn in_folder(project: &Path, root: &Path) -> Option<Map<String, Value>> {
    let mut options = Map::new();
    let folder = relative(project, root)?;
    if !folder.is_empty() {
        options.insert("folder".into(), json!(folder));
    }
    // For the form to show what is used.
    options.insert("buildFolder".into(), json!(BUILD));
    options.insert("buildType".into(), json!(DEBUG));
    Some(options)
}

fn stem(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default();
    stem.to_string_lossy().into_owned()
}

fn main_line(path: &Path, text: &str) -> Option<usize> {
    source::read(text).main.filter(|_| project::is_source(path))
}

/// The line of the file at `path` that starts its program.
pub fn program_places(path: &Path, text: &str) -> Vec<Value> {
    main_line(path, text)
        .map(|line| json!({ "line": line, "name": stem(path) }))
        .into_iter()
        .collect()
}

/// A configuration running the program with the main function in the file at `path`.
pub fn produce_program(project: &Path, path: &Path, text: &str) -> Option<Value> {
    main_line(path, text)?;
    let built = project::root(project, path)
        .and_then(|root| Some((project::target(&root, path)?, in_folder(project, &root)?)));
    let (name, options) = match built {
        Some((target, mut options)) => {
            options.insert("target".into(), json!(target));
            (target, options)
        }
        None => {
            let file = json!(relative(project, path)?);
            (stem(path), Map::from_iter([("file".to_string(), file)]))
        }
    };
    Some(json!({ "name": name, "options": options }))
}

/// The lines of the file at `path` that declare a test.
pub fn test_places(project: &Path, path: &Path, text: &str) -> Vec<Value> {
    let tests = source::read(text).tests;
    let root = Some(path).filter(|path| project::is_source(path) && !tests.is_empty());
    let Some(root) = root.and_then(|path| project::root(project, path)) else {
        return Vec::new();
    };
    tests
        .into_iter()
        .map(|(line, name)| {
            json!({ "line": line, "name": name, "location": location(&root, &name) })
        })
        .collect()
}

/// A configuration of the test at `line` of the file at `path`, or of all the project's.
pub fn produce_test(project: &Path, path: &Path, text: &str, line: usize) -> Option<Value> {
    let tests = source::read(text).tests;
    if tests.is_empty() || !project::is_source(path) {
        return None;
    }
    let root = project::root(project, path)?;
    let mut options = in_folder(project, &root)?;
    let name = match tests.into_iter().find(|(at, _)| *at == line) {
        Some((_, name)) => {
            options.insert("test".into(), json!(name));
            name
        }
        None => "CTest".into(),
    };
    Some(json!({ "name": name, "options": options }))
}

/// A configuration of the tests in a folder.
pub fn produce_folder(folder: &TestFolder) -> Option<Value> {
    let mut names = Vec::new();
    let mut root: Option<PathBuf> = None;
    for (own, tests) in folder.found(|path, text| {
        let tests = source::read(text).tests;
        let own = project::root(&folder.project, path).filter(|_| !tests.is_empty())?;
        Some((own, tests))
    }) {
        if *root.get_or_insert_with(|| own.clone()) != own {
            return None;
        }
        names.extend(tests.into_iter().map(|(_, name)| quoted(&name)));
    }
    let root = root?;
    let mut options = in_folder(&folder.project, &root)?;
    if folder.path != root {
        // One with data has a name for each.
        let pattern = format!("^({})($|/)", names.join("|"));
        options.insert("arguments".into(), json!(["-R", pattern]));
    }
    Some(json!({ "name": folder.name()?, "options": options }))
}

/// `text` as a pattern of CTest's that only it matches.
fn quoted(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if "\\^$.*+?()[]|".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Where the test at `location` is written.
pub fn locate(location: &Value) -> Result<Value> {
    let found = location["folder"].as_str().and_then(|folder| {
        let test = location["test"].as_str()?;
        project::test(Path::new(folder), test)
    });
    let (path, line) = found.ok_or_else(|| Error::new("cpp.test-not-found"))?;
    Ok(json!({ "path": path, "line": line + 1 }))
}

#[cfg(test)]
#[path = "run_test.rs"]
mod tests;
