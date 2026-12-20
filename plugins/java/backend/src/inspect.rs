//! `inspect` of the platform's inspector point, which `devforge-cli inspect` calls: every
//! problem of the Java sources of a project folder, outside the IDE.
//!
//! Args `{project, jdk?, classpath?, sourceRoots?, paths?}`: the project folder; the JDK to
//! compile against (else `JAVA_HOME` or the `java` on the `PATH`); the jars of its libraries;
//! its source folders (else every Java file under it, build output skipped); and the files or
//! folders to report on (else all). It answers `{problems: [{path, start, end, severity, key,
//! params}]}`, offsets in bytes, `key` a message of the plugin, in the order of path and text.
//!
//! What the project's build would add (generated sources, libraries not given) is not known
//! here, so a type of a library left out shows as unknown.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use devforge_base::{Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::jdk_index;
use crate::navigation::{Navigation, Sources};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Args {
    project: PathBuf,
    jdk: Option<PathBuf>,
    #[serde(default)]
    classpath: Vec<PathBuf>,
    #[serde(default)]
    source_roots: Vec<PathBuf>,
    #[serde(default)]
    paths: Vec<PathBuf>,
}

/// The project as the arguments describe it.
struct Given {
    workspace: Value,
    jdk: Option<PathBuf>,
}

impl Sources for Given {
    fn workspace(&self, _root: &Path) -> Result<Value> {
        Ok(self.workspace.clone())
    }

    fn jdk(&self, _root: &Path) -> Option<PathBuf> {
        self.jdk.clone()
    }
}

fn url(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    if text.starts_with('/') {
        format!("file://{text}")
    } else {
        format!("file:///{text}")
    }
}

/// The workspace model of a project of `source_roots` (none: the whole folder) compiling
/// against `classpath`.
fn workspace(source_roots: &[PathBuf], classpath: &[PathBuf]) -> Value {
    let roots: Vec<Value> = source_roots
        .iter()
        .map(|root| json!({ "path": url(root), "kind": "main" }))
        .collect();
    let jars: Vec<String> = classpath.iter().map(|jar| url(jar)).collect();
    json!({ "project": {
        "modules": { "project": {
            "kind": "java",
            "contentRoots": [{ "sourceRoots": roots }],
            "dependencies": [{ "target": { "kind": "library", "name": "classpath" } }],
        } },
        "libraries": { "classpath": { "classes": jars } },
    } })
}

pub fn inspect(args: Value) -> Result<Value> {
    let Args {
        project,
        jdk,
        classpath,
        source_roots,
        paths,
    } = serde_json::from_value(args)
        .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
    let jdk = jdk.or_else(jdk_index::jdk_home);
    if jdk.is_none() {
        eprintln!("devforge-java: no JDK was found, so its classes are taken as unknown");
    }
    let given = Given {
        workspace: workspace(&source_roots, &classpath),
        jdk,
    };
    let navigation = Arc::new(Navigation::default());
    let model = navigation.project(&project, &given)?;
    let wanted = |path: &Path| paths.is_empty() || paths.iter().any(|p| path.starts_with(p));
    let mut files: Vec<_> = model
        .sources()
        .iter()
        .filter(|file| wanted(&file.path))
        .collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let mut problems = Vec::new();
    for file in files {
        let mut found = devforge_java_ide::analyze(&file.text).diagnostics;
        found.extend(model.semantic_diagnostics(file));
        found.sort_by(|a, b| (a.start, a.end, a.key).cmp(&(b.start, b.end, b.key)));
        found.dedup();
        for problem in found {
            problems.push(json!({
                "path": file.path,
                "start": problem.start,
                "end": problem.end,
                "severity": problem.severity,
                "key": problem.key,
                "params": problem.params,
            }));
        }
    }
    Ok(json!({ "problems": problems }))
}

#[cfg(test)]
#[path = "inspect_test.rs"]
mod tests;
