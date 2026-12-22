//! What a tool checks: the project's Java sources and classes, as the project model
//! (`workspace/get`) names them, and the rules the project keeps for the tool.

use std::path::{Path, PathBuf};

use serde_json::Value;

/// The files that hold a project's Checkstyle configuration, the first one there counting.
const CHECKSTYLE_FILES: [&str; 5] = [
    "config/checkstyle/checkstyle.xml",
    "checkstyle.xml",
    ".checkstyle.xml",
    "etc/checkstyle.xml",
    "src/checkstyle/checkstyle.xml",
];
/// Those that hold its PMD rule set.
const PMD_FILES: [&str; 6] = [
    "config/pmd/pmd.xml",
    "config/pmd/ruleset.xml",
    "pmd.xml",
    "pmd-ruleset.xml",
    "ruleset.xml",
    "src/pmd/ruleset.xml",
];
/// Those that hold what SpotBugs leaves out.
const SPOTBUGS_FILES: [&str; 4] = [
    "config/spotbugs/exclude.xml",
    "spotbugs-exclude.xml",
    "spotbugs-exclude-filter.xml",
    "findbugs-exclude.xml",
];

/// The user's choices for the tools.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choices {
    pub checkstyle: String,
    pub pmd: String,
    pub spotbugs: bool,
    pub open_files: bool,
}

impl Choices {
    pub const KEYS: [&'static str; 4] = [
        "java-quality.checkstyle",
        "java-quality.pmd",
        "java-quality.spotbugs",
        "java-quality.openFiles",
    ];

    pub fn of(settings: &serde_json::Map<String, Value>) -> Self {
        let text = |key: &str, default: &str| {
            settings
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or(default)
                .to_string()
        };
        let on = |key: &str| settings.get(key).and_then(Value::as_bool).unwrap_or(true);
        Self {
            checkstyle: text(Self::KEYS[0], "project"),
            pmd: text(Self::KEYS[1], "auto"),
            spotbugs: on(Self::KEYS[2]),
            open_files: on(Self::KEYS[3]),
        }
    }
}

fn first_file(project: &Path, names: &[&str]) -> Option<PathBuf> {
    names
        .iter()
        .map(|name| project.join(name))
        .find(|path| path.is_file())
}

/// The rules `tool` checks the project at `project` by, empty for the tool's own default;
/// `None` when it does not check it.
pub fn rules(tool: &str, project: &Path, choices: &Choices) -> Option<String> {
    let shown = |path: PathBuf| path.display().to_string();
    match tool {
        "checkstyle" => match choices.checkstyle.as_str() {
            "google" => Some("/google_checks.xml".into()),
            "sun" => Some("/sun_checks.xml".into()),
            "project" => first_file(project, &CHECKSTYLE_FILES).map(shown),
            _ => None,
        },
        "pmd" => match (choices.pmd.as_str(), first_file(project, &PMD_FILES)) {
            ("auto" | "project", Some(file)) => Some(shown(file)),
            ("auto", None) => Some(String::new()),
            _ => None,
        },
        "spotbugs" if choices.spotbugs => {
            Some(first_file(project, &SPOTBUGS_FILES).map_or_else(String::new, shown))
        }
        _ => None,
    }
}

/// Whether an open file is checked by `tool`: by rules chosen for the project, not by a default.
pub fn checks_open_files(tool: &str, rules: &str) -> bool {
    matches!(tool, "checkstyle" | "pmd") && !rules.is_empty()
}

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

/// The Java code of a project.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Code {
    /// Source roots, tests too.
    pub sources: Vec<PathBuf>,
    /// Where the classes of both are built, whether or not they are yet.
    pub classes: Vec<PathBuf>,
    /// The jars they are compiled against.
    pub libraries: Vec<PathBuf>,
}

/// The Java code `model` names.
pub fn code(model: &Value) -> Code {
    let mut code = Code::default();
    let add = |to: &mut Vec<PathBuf>, path: &Value| {
        if let Some(path) = path.as_str().and_then(local)
            && !to.contains(&path)
        {
            to.push(path);
        }
    };
    let modules = model["modules"].as_object().into_iter().flatten();
    for (_, module) in modules.filter(|(_, module)| module["kind"] == "java") {
        for content in module["contentRoots"].as_array().into_iter().flatten() {
            for root in content["sourceRoots"].as_array().into_iter().flatten() {
                if matches!(root["kind"].as_str(), Some("main" | "test")) {
                    add(&mut code.sources, &root["path"]);
                }
            }
        }
        for kind in ["output", "testOutput"] {
            add(&mut code.classes, &module["properties"]["java"][kind]);
        }
    }
    for (_, library) in model["libraries"].as_object().into_iter().flatten() {
        for jar in library["classes"].as_array().into_iter().flatten() {
            add(&mut code.libraries, jar);
        }
    }
    code
}

/// The runner's job file: what to check, one `key=value` a line.
pub fn job(project: &Path, rules: &str, code: &Code) -> String {
    let mut lines = vec![
        format!("project={}", project.display()),
        format!("rules={rules}"),
    ];
    for (key, paths) in [
        ("source", &code.sources),
        ("classes", &code.classes),
        ("library", &code.libraries),
    ] {
        lines.extend(paths.iter().map(|path| format!("{key}={}", path.display())));
    }
    lines.push(String::new());
    lines.join("\n")
}

#[cfg(test)]
#[path = "project_test.rs"]
mod tests;
