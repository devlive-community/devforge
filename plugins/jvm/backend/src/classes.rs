//! Keeps a project's compiled classes such that they can replace those a running JVM loaded.
//!
//! A JVM replaces a class only by one with the same methods and fields. Compilers add some of
//! their own for lambdas and switches over enums, each naming them its own way: a class that
//! `javac` compiled before the program started (the build system's compiler) cannot be replaced
//! by what the Java language server's compiler makes of the same source.
//!
//! So a debugger asks the service `devforge:jvm/classes@1.0.0` (implementation `classes`)
//! `remember` (`{project}`) before the program loads its classes: which classes are there and
//! which compiler made them. Once the language server has compiled what the user changed it
//! asks `recompile` (`{project}` → `{classes}`, how many): those of the changed classes that did
//! not come from the language server's compiler are compiled by `javac`, into a folder of its
//! own, and take the place of what the language server wrote. When `javac` cannot compile them
//! the language server's stay.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use devforge_base::{Error, Result};
use serde_json::Value;

use crate::requirements::major;
use crate::run::local;

/// The implementation of the classes service.
pub const IMPLEMENTATION: &str = "classes";

/// A class file as it was.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Seen {
    length: u64,
    modified: Option<SystemTime>,
    /// Whether the language server's compiler made it.
    server: bool,
}

/// The classes of a project as they were when they were last looked at.
#[derive(Debug, Clone, Default)]
pub struct Remembered {
    files: BTreeMap<PathBuf, Seen>,
}

/// The texts of a class file's constant pool; none when it is not a class file.
fn texts(class: &[u8]) -> Option<Vec<&str>> {
    let number = |at: usize| -> Option<usize> {
        let bytes = class.get(at..at + 2)?;
        Some(usize::from(u16::from_be_bytes([bytes[0], bytes[1]])))
    };
    if class.get(..4)? != [0xCA, 0xFE, 0xBA, 0xBE] {
        return None;
    }
    let count = number(8)?;
    let (mut at, mut index) = (10, 1);
    let mut found = Vec::new();
    while index < count {
        let size = match class.get(at)? {
            1 => {
                let length = number(at + 1)?;
                if let Ok(text) = std::str::from_utf8(class.get(at + 3..at + 3 + length)?) {
                    found.push(text);
                }
                3 + length
            }
            3 | 4 | 9 | 10 | 11 | 12 | 17 | 18 => 5,
            5 | 6 => {
                // These take two places.
                index += 1;
                9
            }
            7 | 8 | 16 | 19 | 20 => 3,
            15 => 4,
            _ => return None,
        };
        at += size;
        index += 1;
    }
    Some(found)
}

/// Whether the language server's compiler made a class with these `texts`: it numbers its
/// lambdas (`lambda$0`), where `javac` names their method too (`lambda$run$0`), and keeps the
/// tables of its switches in the class itself.
fn made_by_server(texts: &[&str]) -> bool {
    texts.iter().any(|text| {
        text.starts_with("$SWITCH_TABLE$")
            || text
                .strip_prefix("lambda$")
                .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
    })
}

/// A module's classes of one kind and where their sources are.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Output {
    module: String,
    dir: PathBuf,
    roots: Vec<PathBuf>,
}

/// The class folders of `model` (`workspace/get`'s `project`).
fn outputs(model: &Value) -> Vec<Output> {
    let mut found = Vec::new();
    for (name, module) in model["modules"].as_object().into_iter().flatten() {
        for (key, kind) in [("output", "main"), ("testOutput", "test")] {
            let dir = module["properties"]["java"][key].as_str().and_then(local);
            let Some(dir) = dir.filter(|dir| dir.is_dir()) else {
                continue;
            };
            let contents = module["contentRoots"].as_array().into_iter().flatten();
            let roots = contents
                .flat_map(|content| content["sourceRoots"].as_array().into_iter().flatten())
                .filter(|root| root["kind"] == kind)
                .filter_map(|root| root["path"].as_str().and_then(local))
                .collect();
            found.push(Output {
                module: name.clone(),
                dir,
                roots,
            });
        }
    }
    found
}

/// The class files under `dir`.
fn class_files(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => folders.push(path),
                Ok(kind) if kind.is_file() && path.extension().is_some_and(|e| e == "class") => {
                    found.push(path);
                }
                _ => {}
            }
        }
    }
    found
}

fn stamp(path: &Path) -> Option<(u64, Option<SystemTime>)> {
    let data = std::fs::metadata(path).ok()?;
    Some((data.len(), data.modified().ok()))
}

/// Looks at the classes of `model`.
pub fn remember(model: &Value) -> Remembered {
    let mut files = BTreeMap::new();
    for output in outputs(model) {
        for path in class_files(&output.dir) {
            let (Some((length, modified)), Ok(bytes)) = (stamp(&path), std::fs::read(&path)) else {
                continue;
            };
            let server = texts(&bytes).is_some_and(|texts| made_by_server(&texts));
            files.insert(
                path,
                Seen {
                    length,
                    modified,
                    server,
                },
            );
        }
    }
    Remembered { files }
}

/// Everything `module` and what it depends on compile with; what was never built is left out.
fn compile_classpath(model: &Value, module: &str) -> Vec<PathBuf> {
    let mut entries: Vec<PathBuf> = Vec::new();
    let mut seen = BTreeSet::new();
    let mut queue = VecDeque::from([module.to_string()]);
    while let Some(name) = queue.pop_front() {
        if !seen.insert(name.clone()) {
            continue;
        }
        let entity = &model["modules"][&name];
        for key in ["output", "testOutput", "kotlinOutput", "testKotlinOutput"] {
            entries.extend(entity["properties"]["java"][key].as_str().and_then(local));
        }
        for dependency in entity["dependencies"].as_array().into_iter().flatten() {
            let target = &dependency["target"];
            let Some(target_name) = target["name"].as_str() else {
                continue;
            };
            match target["kind"].as_str() {
                Some("module") => queue.push_back(target_name.to_string()),
                Some("library") => {
                    let jars = model["libraries"][target_name]["classes"].as_array();
                    entries.extend(
                        jars.into_iter()
                            .flatten()
                            .filter_map(|jar| jar.as_str().and_then(local)),
                    );
                }
                _ => {}
            }
        }
    }
    entries.retain(|entry| entry.exists());
    entries
}

/// The source of the class file at `relative` (to its class folder), by the name it records.
fn source_of(relative: &Path, texts: &[&str], roots: &[PathBuf]) -> Option<PathBuf> {
    let package = relative.parent()?;
    let names = texts
        .iter()
        .filter(|text| text.ends_with(".java") && !text.contains(['/', '\\', ' ']));
    names
        .flat_map(|name| roots.iter().map(move |root| root.join(package).join(name)))
        .find(|path| path.is_file())
}

/// What compiles again: the sources of one class folder and the classes wanted of them.
#[derive(Debug, Default, PartialEq, Eq)]
struct Work {
    sources: BTreeSet<PathBuf>,
    /// Relative to the class folder.
    classes: BTreeSet<PathBuf>,
}

/// The classes in `output` that changed since they were `remembered` and which the language
/// server's compiler did not make then; the changes are remembered.
fn changed(output: &Output, remembered: &mut Remembered) -> Work {
    let mut work = Work::default();
    for path in class_files(&output.dir) {
        let Some(seen) = remembered.files.get_mut(&path) else {
            // Not there when the program started: it can load any.
            continue;
        };
        let Some((length, modified)) = stamp(&path) else {
            continue;
        };
        if (seen.length, seen.modified) == (length, modified) {
            continue;
        }
        (seen.length, seen.modified) = (length, modified);
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let (Ok(relative), Some(texts), false) =
            (path.strip_prefix(&output.dir), texts(&bytes), seen.server)
        else {
            continue;
        };
        if let Some(source) = source_of(relative, &texts, &output.roots) {
            work.sources.insert(source);
            work.classes.insert(relative.to_path_buf());
        }
    }
    work
}

/// `javac`'s arguments for `sources`, its classes going to `to`; `level` is the module's
/// language level and `version` `javac`'s own.
fn arguments(
    sources: &BTreeSet<PathBuf>,
    to: &Path,
    level: Option<&str>,
    version: u32,
) -> Vec<String> {
    let text = |path: &Path| path.display().to_string();
    let mut args: Vec<String> = ["-g", "-parameters", "-nowarn", "-encoding", "UTF-8"]
        .map(String::from)
        .to_vec();
    if let Some(level) = level.filter(|level| major(level).is_some()) {
        args.extend(["-source", level, "-target", level].map(String::from));
    }
    // Later ones run annotation processors only when told to.
    if version >= 21 {
        args.push("-proc:full".into());
    }
    args.extend(["-d".into(), text(to), "-s".into(), text(to)]);
    args.extend(sources.iter().map(|source| text(source)));
    args
}

fn failed(error: &std::io::Error) -> Error {
    Error::new("run.recompile-failed").with("reason", error.to_string())
}

/// Compiles again, with the `javac` of version `version` that `compiler` finds for a module's
/// language level, the changed classes of `model` that must come from it. Answers how many did.
pub fn recompile(
    model: &Value,
    remembered: &mut Remembered,
    compiler: impl Fn(Option<&str>) -> Option<(PathBuf, u32)>,
) -> Result<usize> {
    let mut replaced = 0;
    for output in outputs(model) {
        let work = changed(&output, remembered);
        if work.sources.is_empty() {
            continue;
        }
        let level =
            model["modules"][&output.module]["properties"]["java"]["languageLevel"].as_str();
        let Some((javac, version)) = compiler(level) else {
            continue;
        };
        let classpath = std::env::join_paths(compile_classpath(model, &output.module))
            .map_err(|e| Error::new("run.classpath-invalid").with("reason", e.to_string()))?;
        let to = Folder::new().map_err(|e| failed(&e))?;
        let mut command = std::process::Command::new(javac);
        command
            .args(arguments(&work.sources, &to.0, level, version))
            .env("CLASSPATH", classpath)
            .stdin(std::process::Stdio::null());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
        let made = command.output().map_err(|e| failed(&e))?;
        if !made.status.success() {
            continue;
        }
        for class in &work.classes {
            let (from, path) = (to.0.join(class), output.dir.join(class));
            if !from.is_file() {
                continue;
            }
            std::fs::copy(&from, &path).map_err(|e| failed(&e))?;
            if let (Some(seen), Some((length, modified))) =
                (remembered.files.get_mut(&path), stamp(&path))
            {
                (seen.length, seen.modified) = (length, modified);
            }
            replaced += 1;
        }
    }
    Ok(replaced)
}

/// A folder of its own for what `javac` writes, removed with it.
struct Folder(PathBuf);

impl Folder {
    fn new() -> std::io::Result<Self> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let name = format!("devforge-classes-{}-{next}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
#[path = "classes_test.rs"]
mod tests;
