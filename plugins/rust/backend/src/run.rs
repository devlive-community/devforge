//! How the IDE runs, tests and debugs with Cargo.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_native::lldb;
use devforge_native::programs::variables;
use devforge_process_sdk::test_folder::{TestFolder, shared_start};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::package::{self, Place, Target};
use crate::runner::{COMMAND, DOC, Debugger, JOB, Job, NUL, location};
use crate::source;

/// The options of a configuration that runs a program.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProgramOptions {
    /// Where Cargo runs, the folder of a `Cargo.toml`.
    pub folder: String,
    pub package: String,
    pub binary: String,
    pub example: String,
    pub arguments: Vec<String>,
    /// Cargo's own, such as `--release`.
    pub build_flags: Vec<String>,
    pub environment: Vec<String>,
}

/// The options of a configuration that runs tests.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TestOptions {
    pub folder: String,
    pub package: String,
    /// Cargo's flags for what has the tests, such as `--lib` or `--test api`.
    pub target: String,
    /// The only test to run, or a module with `::` at its end.
    pub test: String,
    /// Cargo's own, and after `--` those of the tests.
    pub arguments: Vec<String>,
    pub environment: Vec<String>,
}

/// The programs to use.
#[derive(Debug, Clone, Copy)]
pub struct Programs<'a> {
    pub cargo: &'a Path,
    /// This plugin's own.
    pub own: &'a Path,
    /// The `PATH` that has Cargo, if it is not that of the IDE.
    pub path: Option<&'a str>,
}

/// `flag` with `value`, unless that is empty.
fn flag(flags: &mut Vec<String>, flag: &str, value: &str) {
    let value = value.trim();
    if !value.is_empty() {
        flags.extend([flag.to_string(), value.to_string()]);
    }
}

fn filled(entries: &[String]) -> impl Iterator<Item = String> + '_ {
    entries.iter().filter(|e| !e.trim().is_empty()).cloned()
}

fn program_flags(options: &ProgramOptions) -> Vec<String> {
    let mut flags = Vec::new();
    flag(&mut flags, "--package", &options.package);
    flag(&mut flags, "--bin", &options.binary);
    flag(&mut flags, "--example", &options.example);
    flags.extend(filled(&options.build_flags));
    flags
}

/// How the IDE starts this plugin's program with `job`.
fn working(job: &Job, environment: &[String], programs: &Programs<'_>) -> Result<Value> {
    let mut env = variables(environment, programs.path)?;
    let text = serde_json::to_string(job)
        .map_err(|e| Error::new("native.io").with("reason", e.to_string()))?;
    env.insert(JOB.into(), json!(text));
    Ok(json!({
        "command": programs.own,
        "args": [COMMAND],
        "env": env,
        "cwd": job.folder,
    }))
}

/// How the IDE runs a program.
pub fn program(project: &Path, options: &ProgramOptions, programs: &Programs<'_>) -> Result<Value> {
    let mut args = vec!["run".to_string()];
    args.extend(program_flags(options));
    if !options.arguments.is_empty() {
        args.push("--".into());
        args.extend(options.arguments.iter().cloned());
    }
    Ok(json!({
        "command": programs.cargo,
        "args": args,
        "env": variables(&options.environment, programs.path)?,
        "cwd": project.join(options.folder.trim()),
    }))
}

/// How the IDE debugs a program with the adapter at `lldb`.
pub fn debug_program(
    project: &Path,
    options: &ProgramOptions,
    programs: &Programs<'_>,
    lldb: PathBuf,
) -> Result<Value> {
    let port = lldb::free_port()?;
    let job = Job {
        project: project.to_path_buf(),
        cargo: programs.cargo.to_path_buf(),
        folder: project.join(options.folder.trim()),
        flags: program_flags(options),
        args: options.arguments.clone(),
        tests: false,
        debugger: Some(Debugger { lldb, port }),
    };
    let launch = working(&job, &options.environment, programs)?;
    Ok(lldb::answer(port, &launch))
}

/// Cargo's flags and the harness's arguments for the tests with the ids `only`.
fn again(only: &[String]) -> (Vec<String>, Vec<String>) {
    let (mut packages, mut targets) = (Vec::<&str>::new(), Vec::<&str>::new());
    let mut names: Vec<String> = Vec::new();
    for id in only {
        let mut parts = id.splitn(3, NUL);
        let mut part = || parts.next().unwrap_or_default();
        let (package, target, name) = (part(), part(), part());
        if !packages.contains(&package) {
            packages.push(package);
        }
        if !targets.contains(&target) {
            targets.push(target);
        }
        if !name.is_empty() && !names.iter().any(|known| known == name) {
            names.push(name.into());
        }
    }
    let mut flags = Vec::new();
    for package in packages {
        flag(&mut flags, "--package", package);
    }
    // Cargo does not take documentation together with others: all are looked through then.
    if targets.len() == 1 || !targets.contains(&DOC) {
        let parts = targets.iter().flat_map(|target| target.split_whitespace());
        flags.extend(parts.map(str::to_string));
    }
    if !names.is_empty() {
        names.push("--exact".into());
    }
    (flags, names)
}

fn test_job(
    project: &Path,
    options: &TestOptions,
    only: &[String],
    programs: &Programs<'_>,
) -> Job {
    let (mut flags, mut args) = if only.is_empty() {
        let mut flags = Vec::new();
        flag(&mut flags, "--package", &options.package);
        flags.extend(options.target.split_whitespace().map(str::to_string));
        let mut args = Vec::new();
        let test = options.test.trim();
        if !test.is_empty() {
            args.push(test.to_string());
            if !test.ends_with("::") {
                args.push("--exact".into());
            }
        }
        (flags, args)
    } else {
        again(only)
    };
    let own: Vec<String> = filled(&options.arguments).collect();
    let mut parts = own.splitn(2, |argument| argument == "--");
    flags.extend(parts.next().unwrap_or_default().iter().cloned());
    args.extend(parts.next().unwrap_or_default().iter().cloned());
    Job {
        project: project.to_path_buf(),
        cargo: programs.cargo.to_path_buf(),
        folder: project.join(options.folder.trim()),
        flags,
        args,
        tests: true,
        debugger: None,
    }
}

/// How the IDE runs tests.
pub fn tests(
    project: &Path,
    options: &TestOptions,
    only: &[String],
    programs: &Programs<'_>,
) -> Result<Value> {
    let job = test_job(project, options, only, programs);
    working(&job, &options.environment, programs)
}

/// How the IDE debugs tests with the adapter at `lldb`.
pub fn debug_tests(
    project: &Path,
    options: &TestOptions,
    only: &[String],
    programs: &Programs<'_>,
    lldb: PathBuf,
) -> Result<Value> {
    let mut job = test_job(project, options, only, programs);
    if job.flags.iter().any(|flag| flag == DOC) {
        return Err(Error::new("rust.debug-documentation"));
    }
    let port = lldb::free_port()?;
    job.debugger = Some(Debugger { lldb, port });
    let launch = working(&job, &options.environment, programs)?;
    Ok(lldb::answer(port, &launch))
}

/// The options that every configuration for something in `place` has.
fn options(project: &Path, place: &Place) -> Option<Map<String, Value>> {
    let package = &place.package;
    let mut options = Map::new();
    let folder = package.workspace.strip_prefix(project).ok()?;
    if !folder.as_os_str().is_empty() {
        let folder = folder.to_string_lossy().replace('\\', "/");
        options.insert("folder".into(), json!(folder));
    }
    if package.workspace != package.folder {
        options.insert("package".into(), json!(package.name));
    }
    Some(options)
}

/// The line of the main function of the file at `path`, if Cargo runs that, and what it is.
fn main_of(project: &Path, path: &Path, text: &str) -> Option<(usize, Place, &'static str)> {
    let line = source::read(text).main?;
    let place = package::place(project, path).filter(|place| place.modules.is_empty())?;
    let option = match place.target {
        Target::Bin(_) => "binary",
        Target::Example(_) => "example",
        _ => return None,
    };
    Some((line, place, option))
}

fn name_of(target: &Target) -> &str {
    match target {
        Target::Lib => "",
        Target::Bin(name) | Target::Example(name) | Target::Test(name) | Target::Bench(name) => {
            name
        }
    }
}

/// The line of the file at `path` that starts its program.
pub fn program_places(project: &Path, path: &Path, text: &str) -> Vec<Value> {
    main_of(project, path, text)
        .map(|(line, place, _)| json!({ "line": line, "name": name_of(&place.target) }))
        .into_iter()
        .collect()
}

/// A configuration running the program that starts with the file at `path`.
pub fn produce_program(project: &Path, path: &Path, text: &str) -> Option<Value> {
    let (_, place, option) = main_of(project, path, text)?;
    let mut options = options(project, &place)?;
    let name = name_of(&place.target);
    options.insert(option.into(), json!(name));
    Some(json!({ "name": name, "options": options }))
}

/// Something in a file that runs tests: one, or a module with several.
struct Tests {
    line: usize,
    /// Named from the start of its target, a module with `::` at its end.
    name: String,
}

impl Tests {
    fn title(&self) -> &str {
        self.name.trim_end_matches(':')
    }
}

/// The tests of the file at `path` and its modules that have some, in the order of their lines.
fn tests_of(place: &Place, path: &Path, text: &str) -> Vec<Tests> {
    let source = source::read(text);
    let mut found = package::suites(path, &source);
    found.extend(source.suites);
    for (_, name) in &mut found {
        name.push_str("::");
    }
    found.extend(source.tests);
    found.sort();
    let named = |(line, name): (usize, String)| {
        let mut parts = place.modules.clone();
        parts.push(name);
        Tests {
            line,
            name: parts.join("::"),
        }
    };
    found.into_iter().map(named).collect()
}

/// The lines of the file at `path` that declare a test.
pub fn test_places(project: &Path, path: &Path, text: &str) -> Vec<Value> {
    let Some(place) = package::place(project, path) else {
        return Vec::new();
    };
    tests_of(&place, path, text)
        .iter()
        .map(|tests| {
            let location = location(&place.root, tests.title());
            json!({ "line": tests.line, "name": tests.title(), "location": location })
        })
        .collect()
}

/// A configuration of the test at `line` of the file at `path`, or of all in the file.
pub fn produce_test(project: &Path, path: &Path, text: &str, line: usize) -> Option<Value> {
    let place = package::place(project, path)?;
    let tests = tests_of(&place, path, text);
    if tests.is_empty() {
        return None;
    }
    let mut options = options(project, &place)?;
    options.insert("target".into(), json!(place.target.flags()));
    let one = tests.into_iter().find(|tests| tests.line == line);
    let test = match one {
        Some(tests) => tests.name,
        None if place.modules.is_empty() => String::new(),
        None => format!("{}::", place.modules.join("::")),
    };
    let name = match test.as_str() {
        "" => format!("{} {}", place.package.name, place.target.flags()),
        test => test.trim_end_matches(':').to_string(),
    };
    if !test.is_empty() {
        options.insert("test".into(), json!(test));
    }
    Some(json!({ "name": name, "options": options }))
}

/// A configuration of the tests in a folder.
pub fn produce_folder(folder: &TestFolder) -> Option<Value> {
    let places: Vec<Place> = folder
        .found(|path, text| {
            let place = package::place(&folder.project, path)?;
            (!source::read(text).tests.is_empty()).then_some(place)
        })
        .collect();
    let first = places.first()?;
    let mut options = options(&folder.project, first)?;
    let packages: BTreeSet<&Path> = places.iter().map(|p| p.package.folder.as_path()).collect();
    if packages.len() > 1 {
        if places
            .iter()
            .any(|p| p.package.workspace != first.package.workspace)
        {
            return None;
        }
        options.remove("package");
        if folder.path != first.package.workspace {
            let names: BTreeSet<&str> = places.iter().map(|p| p.package.name.as_str()).collect();
            let flags: Vec<&str> = names.into_iter().flat_map(|n| ["--package", n]).collect();
            options.insert("arguments".into(), json!(flags));
        }
    } else if folder.path != first.package.folder {
        let targets: BTreeSet<String> = places.iter().map(|p| p.target.flags()).collect();
        if targets.len() == 1 {
            let modules: Vec<String> = places.iter().map(|p| p.modules.join("::")).collect();
            let shared = shared_start(modules.iter().map(String::as_str), "::");
            if let Some(shared) = shared.filter(|shared| !shared.is_empty()) {
                options.insert("test".into(), json!(format!("{shared}::")));
            }
        }
        let targets: Vec<String> = targets.into_iter().collect();
        options.insert("target".into(), json!(targets.join(" ")));
    }
    Some(json!({ "name": folder.name()?, "options": options }))
}

/// Where the test at `location` is written.
pub fn locate(location: &Value) -> Result<Value> {
    let text = |key: &str| location[key].as_str();
    let doc = || {
        // `src/lib.rs - add (line 2)`
        let (file, rest) = text("doc")?.split_once(" - ")?;
        let line = rest.rsplit_once("(line ")?.1.trim_end_matches(')');
        let path = Path::new(text("folder")?).join(file);
        let line: usize = line.parse().ok()?;
        path.is_file().then_some((path, line))
    };
    let test = || {
        let root = Path::new(text("root")?);
        match text("test")? {
            // The program itself is shown at its first line.
            "" => Some((root.to_path_buf(), 1)),
            test => package::test(root, test).map(|(path, line)| (path, line + 1)),
        }
    };
    let (path, line) = test()
        .or_else(doc)
        .ok_or_else(|| Error::new("rust.test-not-found"))?;
    Ok(json!({ "path": path, "line": line }))
}

#[cfg(test)]
#[path = "run_test.rs"]
mod tests;
