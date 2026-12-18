//! The dependency analyzer: every artifact a module's dependency tree reaches, each with the
//! places it is reached from, the version Maven kept and the ones it left out. An artifact is
//! in conflict when the tree asks for versions other than the kept one.
//!
//! [`analyze`] reads the tree of the full import's answer, where a node Maven left out has
//! `omitted` (the version it kept instead) and a node whose version dependency management
//! changed has `managedFrom` (the version asked for).

use std::collections::BTreeMap;

use serde_json::{Value, json};

fn text<'a>(node: &'a Value, key: &str) -> &'a str {
    node[key].as_str().unwrap_or_default()
}

/// `group:artifact`, with `:classifier` when there is one.
fn name(node: &Value) -> String {
    let mut name = format!("{}:{}", text(node, "groupId"), text(node, "artifactId"));
    let classifier = text(node, "classifier");
    if !classifier.is_empty() {
        name.push(':');
        name.push_str(classifier);
    }
    name
}

#[derive(Default)]
struct Artifact {
    kept: Option<String>,
    occurrences: Vec<Value>,
    versions: Vec<String>,
}

fn walk(nodes: &[Value], path: &mut Vec<String>, found: &mut BTreeMap<String, Artifact>) {
    for node in nodes {
        let name = name(node);
        let version = text(node, "version").to_string();
        let omitted = node["omitted"].as_str();
        let artifact = found.entry(name.clone()).or_default();
        let kept = omitted.unwrap_or(&version).to_string();
        artifact.kept.get_or_insert(kept);
        if !artifact.versions.contains(&version) {
            artifact.versions.push(version.clone());
        }
        artifact.occurrences.push(json!({
            "version": version,
            "scope": text(node, "scope"),
            "omitted": omitted,
            "managedFrom": node["managedFrom"].as_str(),
            "path": path.clone(),
        }));
        if let Some(children) = node["children"].as_array() {
            path.push(format!("{name}:{version}"));
            walk(children, path, found);
            path.pop();
        }
    }
}

/// What the analyzer shows of a module's dependency `tree`: `{artifacts: [{name, kept,
/// conflict, versions, occurrences: [{version, scope, omitted, managedFrom, path}]}]}`, those in
/// conflict first, then by name. `path` names the dependencies from the module down to the
/// occurrence's parent (`group:artifact:version`), empty for a direct dependency.
pub fn analyze(tree: &[Value]) -> Value {
    let mut found = BTreeMap::new();
    walk(tree, &mut Vec::new(), &mut found);
    let mut artifacts: Vec<(bool, String, Value)> = found
        .into_iter()
        .map(|(name, artifact)| {
            let kept = artifact.kept.unwrap_or_default();
            let conflict = artifact.versions.iter().any(|v| *v != kept);
            let value = json!({
                "name": name,
                "kept": kept,
                "conflict": conflict,
                "versions": artifact.versions,
                "occurrences": artifact.occurrences,
            });
            (!conflict, name, value)
        })
        .collect();
    artifacts.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    json!({ "artifacts": artifacts.into_iter().map(|(_, _, v)| v).collect::<Vec<_>>() })
}

#[cfg(test)]
#[path = "analyze_test.rs"]
mod tests;
