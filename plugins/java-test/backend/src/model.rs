//! What the project model (`workspace/get`) says about tests: the module a test class belongs
//! to, the class path its tests run on, and the source file of a class.
//!
//! A java module records where its classes are built (`properties.java.output` and
//! `testOutput`, `file://` paths, which every importer writes), and where its Kotlin classes and
//! its resources are when they are apart (`kotlinOutput`, `resourceOutput` and those of the
//! tests). Tests run on the module's test
//! classes, its own classes, the classes of the modules it depends on and the libraries of
//! every scope; for the modules it depends on, their test and provided libraries are left out,
//! as a build does.

use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use serde_json::Value;

/// The path of a model path (`file:///…`).
pub fn local(path: &str) -> Option<PathBuf> {
    let rest = path.strip_prefix("file://")?;
    let bytes = rest.as_bytes();
    // `file:///C:/x` on Windows.
    if cfg!(windows) && bytes.len() > 2 && bytes[0] == b'/' && bytes[2] == b':' {
        return Some(PathBuf::from(&rest[1..]));
    }
    Some(PathBuf::from(rest))
}

/// The source roots of `module` of `kind` (`main`, `test`), or of any kind with `None`.
pub fn source_roots(model: &Value, module: &str, kind: Option<&str>) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for content in model["modules"][module]["contentRoots"]
        .as_array()
        .into_iter()
        .flatten()
    {
        for root in content["sourceRoots"].as_array().into_iter().flatten() {
            if kind.is_some_and(|kind| root["kind"] != kind) {
                continue;
            }
            if let Some(dir) = root["path"].as_str().and_then(local) {
                roots.push(dir);
            }
        }
    }
    roots
}

/// The java modules of `model`, by name.
fn java_modules(model: &Value) -> Vec<String> {
    model["modules"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, module)| module["kind"] == "java")
        .map(|(name, _)| name.clone())
        .collect()
}

/// The source file of class `class` (`a.b.C`, `a.b.C$Inner`) under `roots`: `.java` or `.kt`.
pub fn source_file(roots: &[PathBuf], class: &str) -> Option<PathBuf> {
    let outer = class.split('$').next().unwrap_or(class);
    let base = outer.replace('.', "/");
    roots.iter().find_map(|root| {
        [format!("{base}.java"), format!("{base}.kt")]
            .into_iter()
            .map(|name| root.join(name))
            .find(|path| path.is_file())
    })
}

/// The module a configuration runs the tests of: the one it names; else the java module whose
/// test sources hold `class`, or the package folder of `package`; else the only java module.
pub fn module_of(model: &Value, named: &str, class: &str, package: &str) -> Result<String> {
    if !named.trim().is_empty() {
        let named = named.trim();
        return if model["modules"][named].is_object() {
            Ok(named.to_string())
        } else {
            Err(Error::new("java-test.module-unknown").with("module", named))
        };
    }
    let modules = java_modules(model);
    if !class.trim().is_empty() {
        let class = class.trim();
        return modules
            .iter()
            .find(|module| source_file(&source_roots(model, module, Some("test")), class).is_some())
            .cloned()
            .ok_or_else(|| Error::new("java-test.class-not-found").with("class", class));
    }
    if !package.trim().is_empty() {
        let folder = package.trim().replace('.', "/");
        let holding: Vec<&String> = modules
            .iter()
            .filter(|module| {
                source_roots(model, module, Some("test"))
                    .iter()
                    .any(|root| root.join(&folder).is_dir())
            })
            .collect();
        if let [only] = holding[..] {
            return Ok(only.clone());
        }
    }
    match &modules[..] {
        [only] => Ok(only.clone()),
        _ => Err(Error::new("java-test.module-needed")),
    }
}

/// Where the classes of `module` of `kind` (`output`, `testOutput`) are built, when recorded.
pub fn output(model: &Value, module: &str, kind: &str) -> Option<PathBuf> {
    model["modules"][module]["properties"]["java"][kind]
        .as_str()
        .and_then(local)
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// The folders with the test classes of `module`, which must have been built.
pub fn test_classes(model: &Value, module: &str) -> Result<Vec<PathBuf>> {
    let tests = output(model, module, "testOutput")
        .ok_or_else(|| Error::new("java-test.output-unknown").with("module", module))?;
    let kotlin = output(model, module, "testKotlinOutput");
    let built: Vec<PathBuf> = std::iter::once(tests.clone())
        .chain(kotlin)
        .filter(|dir| dir.is_dir())
        .collect();
    if built.is_empty() {
        return Err(Error::new("java-test.not-built")
            .with("module", module)
            .with("path", tests.display().to_string()));
    }
    Ok(built)
}

/// What the tests of `module` run on, nearest first. Its test classes must have been built;
/// other outputs are left out while they are not there (a module without main sources).
pub fn test_classpath(model: &Value, module: &str) -> Result<Vec<PathBuf>> {
    classpath(model, module, test_classes(model, module)?)
}

/// The module of benchmark class `class`, and whether its test sources hold it: the module
/// named, else the java module with the class in any of its sources.
pub fn benchmark_module(model: &Value, named: &str, class: &str) -> Result<(String, bool)> {
    let holds =
        |module: &str, kind| source_file(&source_roots(model, module, kind), class).is_some();
    let module = if named.trim().is_empty() {
        java_modules(model)
            .into_iter()
            .find(|module| holds(module, None))
            .ok_or_else(|| Error::new("java-test.benchmark-not-found").with("class", class))?
    } else {
        module_of(model, named, "", "")?
    };
    let tests = holds(&module, Some("test"));
    Ok((module, tests))
}

/// What the benchmarks of `module` run on: as its tests do, its test classes left out while
/// they were never built, unless the benchmarks are among them (`tests`).
pub fn benchmark_classpath(model: &Value, module: &str, tests: bool) -> Result<Vec<PathBuf>> {
    let classes = test_classes(model, module);
    classpath(
        model,
        module,
        if tests {
            classes?
        } else {
            classes.unwrap_or_default()
        },
    )
}

/// `entries`, then the rest of what `module` runs on.
fn classpath(model: &Value, module: &str, mut entries: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    let resources = output(model, module, "testResourceOutput");
    entries.extend(resources.filter(|dir| dir.is_dir()));
    let mut add = |path: PathBuf| {
        if !entries.contains(&path) {
            entries.push(path);
        }
    };
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut queue = VecDeque::from([(module.to_string(), true)]);
    while let Some((name, first)) = queue.pop_front() {
        if !seen.insert(name.clone()) {
            continue;
        }
        let entity = &model["modules"][&name];
        if entity.is_null() {
            return Err(Error::new("java-test.module-unknown").with("module", name));
        }
        for key in ["output", "kotlinOutput", "resourceOutput"] {
            if let Some(built) = output(model, &name, key).filter(|dir| dir.is_dir()) {
                add(built);
            }
        }
        for dependency in entity["dependencies"].as_array().into_iter().flatten() {
            let scope = dependency["scope"].as_str().unwrap_or("compile");
            if !first && matches!(scope, "test" | "provided") {
                continue;
            }
            let target = &dependency["target"];
            let Some(target_name) = target["name"].as_str() else {
                continue;
            };
            match target["kind"].as_str() {
                Some("module") => queue.push_back((target_name.to_string(), false)),
                Some("library") => {
                    for jar in strings(&model["libraries"][target_name]["classes"]) {
                        if let Some(path) = local(&jar) {
                            add(path);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    Ok(entries)
}

/// The line (from 1) where `name` is declared in `text`: a method (`name(`) or a class, after
/// the class `within` (the simple name of the class it belongs to) when given.
pub fn line_of(text: &str, name: &str, method: bool, within: Option<&str>) -> Option<usize> {
    let declares = |line: &str, word: &str, method: bool| {
        let mut rest = line;
        while let Some(at) = rest.find(word) {
            let before = rest[..at].chars().next_back();
            let after = &rest[at + word.len()..];
            let starts = before.is_none_or(|c| !(c.is_alphanumeric() || c == '_' || c == '$'));
            let ends = if method {
                // Kotlin's names with spaces are in backticks.
                let after = after.strip_prefix('`').unwrap_or(after);
                after.trim_start().starts_with('(')
            } else {
                after
                    .chars()
                    .next()
                    .is_none_or(|c| !(c.is_alphanumeric() || c == '_' || c == '$'))
                    && (rest[..at].contains("class ")
                        || rest[..at].contains("interface ")
                        || rest[..at].contains("object ")
                        || rest[..at].contains("record ")
                        || rest[..at].contains("enum "))
            };
            if starts && ends {
                return true;
            }
            rest = &rest[at + word.len()..];
        }
        false
    };
    let lines: Vec<&str> = text.lines().collect();
    let from = within
        .and_then(|class| lines.iter().position(|line| declares(line, class, false)))
        .unwrap_or(0);
    lines
        .iter()
        .enumerate()
        .skip(from)
        .find(|(_, line)| declares(line, name, method))
        .map(|(index, _)| index + 1)
}

/// Where the test at `location` (`{class, method?}`, as the runner reports it) is written:
/// the file under the java modules' sources and the line of the method or class.
pub fn locate(model: &Value, location: &Value) -> Option<(PathBuf, Option<usize>)> {
    let class = location["class"].as_str()?;
    let roots: Vec<PathBuf> = java_modules(model)
        .iter()
        .flat_map(|module| source_roots(model, module, None))
        .collect();
    let path = source_file(&roots, class)?;
    let text = std::fs::read_to_string(&path).ok()?;
    let simple = class.rsplit(['.', '$']).next().unwrap_or(class).to_string();
    let line = match location["method"].as_str() {
        Some(method) => line_of(&text, method, true, Some(&simple))
            .or_else(|| line_of(&text, &simple, false, None)),
        None => line_of(&text, &simple, false, None),
    };
    Some((path, line))
}

/// Whether `path` is a jar of `artifact` (`junit-platform-engine-1.10.2.jar`): its version.
pub fn jar_version(path: &Path, artifact: &str) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    let version = name
        .strip_prefix(artifact)?
        .strip_prefix('-')?
        .strip_suffix(".jar")?;
    version
        .starts_with(|c: char| c.is_ascii_digit())
        .then(|| version.to_string())
}

#[cfg(test)]
#[path = "model_test.rs"]
mod tests;
