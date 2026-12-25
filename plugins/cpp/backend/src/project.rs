//! A project of CMake: its targets, as CMake tells them in its file API once it has configured
//! the project, or as its files say before.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::source;

/// Where CMake builds unless told otherwise.
pub const BUILD: &str = "build";
const LISTS: &str = "CMakeLists.txt";
/// How many folders are looked through for a test.
const MANY: usize = 5000;

/// The endings of files that are compiled.
pub fn is_source(path: &Path) -> bool {
    let ending = path.extension().unwrap_or_default();
    is_c(path) || matches!(ending.to_str(), Some("cpp" | "cc" | "cxx" | "c++" | "C"))
}

pub fn is_c(path: &Path) -> bool {
    path.extension().is_some_and(|ending| ending == "c")
}

/// `folder` below `base`, which it is itself when it is empty.
pub fn below(base: &Path, folder: &str) -> PathBuf {
    match folder.trim() {
        "" => base.to_path_buf(),
        folder => base.join(folder),
    }
}

/// Asks CMake to tell of the targets when it configures into `build`.
pub fn ask(build: &Path) -> std::io::Result<()> {
    let folder = build.join(".cmake/api/v1/query/client-devforge");
    std::fs::create_dir_all(&folder)?;
    std::fs::write(folder.join("codemodel-v2"), "")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Executable {
    pub name: String,
    /// Where it is once it is built.
    pub program: PathBuf,
    pub sources: Vec<PathBuf>,
}

/// The programs CMake builds into `build`, for the build type `kind`.
pub fn executables(build: &Path, kind: &str) -> Vec<Executable> {
    told(build, kind).unwrap_or_default()
}

fn told(build: &Path, kind: &str) -> Option<Vec<Executable>> {
    let reply = build.join(".cmake/api/v1/reply");
    let read = |name: &str| -> Option<Value> {
        serde_json::from_slice(&std::fs::read(reply.join(name)).ok()?).ok()
    };
    let names = std::fs::read_dir(&reply).ok()?.flatten();
    // The newest is the last by name.
    let index = names
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("index-"))
        .max()?;
    let index = read(&index)?;
    let model = &index["reply"]["client-devforge"]["codemodel-v2"]["jsonFile"];
    let model = read(model.as_str()?)?;
    let (from, into) = (
        Path::new(model["paths"]["source"].as_str()?),
        Path::new(model["paths"]["build"].as_str()?),
    );
    let all = model["configurations"].as_array()?;
    let chosen = all.iter().find(|one| one["name"] == kind).or(all.first())?;
    let targets = chosen["targets"].as_array()?.iter().filter_map(|target| {
        let target = read(target["jsonFile"].as_str()?)?;
        if target["type"] != "EXECUTABLE" {
            return None;
        }
        let name = target["name"].as_str()?.to_string();
        // With what is made for the debugger beside it.
        let paths = |list: &Value, base: &Path| -> Vec<PathBuf> {
            let list = list.as_array().into_iter().flatten();
            list.filter_map(|one| Some(base.join(one["path"].as_str()?)))
                .collect()
        };
        let disk = target["nameOnDisk"].as_str().unwrap_or(&name);
        let made = paths(&target["artifacts"], into);
        let program = made.iter().find(|path| path.ends_with(disk));
        Some(Executable {
            program: program.or(made.first())?.clone(),
            sources: paths(&target["sources"], from),
            name,
        })
    });
    Some(targets.collect())
}

/// The commands `name(…)` of a CMake file, each as its words.
fn commands(text: &str, name: &str) -> Vec<Vec<String>> {
    let text: String = text
        .lines()
        .map(|line| line.split('#').next().unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    let lower = text.to_ascii_lowercase();
    lower
        .match_indices(name)
        .filter(|(at, _)| !lower[..*at].ends_with(|c: char| c.is_alphanumeric() || c == '_'))
        .filter_map(|(at, _)| {
            let rest = text[at + name.len()..].trim_start().strip_prefix('(')?;
            let words = rest[..rest.find(')')?].split_whitespace();
            Some(words.map(|word| word.trim_matches('"').into()).collect())
        })
        .collect()
}

fn lists(folder: &Path) -> Option<String> {
    std::fs::read_to_string(folder.join(LISTS)).ok()
}

/// The folder of the main CMake file for the file at `path`: the outermost that begins a project.
pub fn root(project: &Path, path: &Path) -> Option<PathBuf> {
    let above: Vec<&Path> = path
        .ancestors()
        .skip(1)
        .take_while(|dir| dir.starts_with(project))
        .filter(|dir| dir.join(LISTS).is_file())
        .collect();
    let begins =
        |dir: &&&Path| lists(dir).is_some_and(|text| !commands(&text, "project").is_empty());
    let main = above.iter().rev().find(begins).or(above.last())?;
    Some(main.to_path_buf())
}

/// The target within the project at `root` that the file at `path` is compiled into.
pub fn target(root: &Path, path: &Path) -> Option<String> {
    let real = |path: &Path| devforge_base::path::canonical(path).unwrap_or(path.to_path_buf());
    let wanted = real(path);
    let all = executables(&root.join(BUILD), "Debug");
    let has = |one: &&Executable| one.sources.iter().any(|source| real(source) == wanted);
    if let Some(found) = all.iter().find(has) {
        return Some(found.name.clone());
    }
    let project = lists(root)
        .and_then(|text| commands(&text, "project").into_iter().next())
        .and_then(|words| words.into_iter().next());
    let folders = path
        .ancestors()
        .skip(1)
        .take_while(|dir| dir.starts_with(root));
    for folder in folders {
        let Some(text) = lists(folder) else {
            continue;
        };
        let programs = commands(&text, "add_executable");
        let names = |words: &&Vec<String>| {
            let mut files = words.iter().skip(1);
            files.any(|word| {
                let word = word.trim_start_matches("${CMAKE_CURRENT_SOURCE_DIR}/");
                folder.join(word) == path
            })
        };
        // Its files may be in a variable.
        let only = || Some(&programs).filter(|all| all.len() == 1)?.first();
        let Some(name) = programs.iter().find(names).or_else(only)?.first() else {
            continue;
        };
        let name = match (name.as_str(), &project) {
            ("${PROJECT_NAME}" | "${CMAKE_PROJECT_NAME}", Some(project)) => project.clone(),
            (name, _) => name.to_string(),
        };
        return (!name.contains('$')).then_some(name);
    }
    None
}

/// The file and line, counted from 0, of the test `name` of the project at `root`, or where its
/// CMake file adds it.
pub fn test(root: &Path, name: &str) -> Option<(PathBuf, usize)> {
    // With values: `Many/Cart.Adds/0`.
    let plain = name.split('/').find(|part| part.contains('.'));
    let plain = plain.unwrap_or(name);
    let mut folders = vec![root.to_path_buf()];
    let (mut at, mut added) = (0, None);
    while let Some(folder) = folders.get(at).cloned().filter(|_| at < MANY) {
        at += 1;
        let mut entries: Vec<_> = std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let path = entry.path();
            let hidden = entry.file_name().to_string_lossy().starts_with('.');
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                if !hidden && !path.join("CMakeCache.txt").is_file() {
                    folders.push(path);
                }
            } else if is_source(&path) {
                let text = std::fs::read(&path).unwrap_or_default();
                let tests = source::read(&String::from_utf8_lossy(&text)).tests;
                if let Some((line, _)) = tests.iter().find(|(_, one)| one == name || one == plain) {
                    return Some((path, *line));
                }
            } else if added.is_none() && path.ends_with(LISTS) {
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                let line = text.lines().position(|line| {
                    let mut words = line.split(|c: char| c.is_whitespace() || "()\"".contains(c));
                    line.to_ascii_lowercase().contains("add_test") && words.any(|word| word == name)
                });
                added = line.map(|line| (path, line));
            }
        }
    }
    added
}

#[cfg(test)]
#[path = "project_test.rs"]
mod tests;
