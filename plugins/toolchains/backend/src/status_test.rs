use std::path::Path;

use devforge_base::{Error, Result};
use devforge_store::Store;
use serde_json::{Value, json};

use super::{Reason, kinds, status};
use crate::model::{Arch, Toolchain, ToolchainKind, ToolchainSource, Version};
use crate::project::{Provider, Providers, choose};
use crate::registry::Registry;

fn kind(name: &str) -> ToolchainKind {
    ToolchainKind::new(name).expect("kind")
}

/// Providers of `(kind, files)`, the version the project gets without asking for one.
struct Fake {
    providers: Vec<(&'static str, Vec<&'static str>)>,
    own: Option<&'static str>,
}

impl Providers for Fake {
    fn list(&self) -> Result<Vec<Provider>> {
        let providers = self.providers.iter();
        Ok(providers
            .map(|(name, files)| Provider {
                plugin: format!("org.example.{name}"),
                id: None,
                kind: kind(name),
                files: files.iter().map(ToString::to_string).collect(),
            })
            .collect())
    }

    fn requirements(&self, _provider: &Provider, _project: &Path) -> Result<Value> {
        Ok(json!({ "requirements": [], "own": self.own }))
    }

    fn detect(&self, _kind: &ToolchainKind) -> Result<()> {
        Ok(())
    }

    fn list_remote(&self, _kind: &ToolchainKind, _query: &Value) -> Result<Vec<Value>> {
        Err(Error::new("unused"))
    }
}

#[test]
fn languages_of_the_project_come_first() {
    let project = tempfile::tempdir().expect("temp");
    std::fs::write(project.path().join("build.gradle"), "").expect("file");
    std::fs::write(project.path().join("A.java"), "").expect("file");
    let providers = Fake {
        providers: vec![
            ("cpp", vec!["*.c"]),
            ("gradle", vec!["build.gradle"]),
            ("jdk", vec!["*.java"]),
        ],
        own: None,
    };
    let known = kinds(&providers, project.path()).expect("kinds");
    let order: Vec<(&str, bool)> = known.iter().map(|k| (k.kind.as_str(), k.own)).collect();
    assert_eq!(order, [("jdk", true), ("gradle", true), ("cpp", false)]);
}

#[test]
fn what_is_used_is_told_with_why() {
    let temp = tempfile::tempdir().expect("temp");
    let project = temp.path().join("project");
    let registry = Registry::new(Store::in_memory().expect("store")).expect("registry");
    let python = kind("python");
    let mut ids = Vec::new();
    for version in ["3.12.1", "3.13.0"] {
        let home = temp.path().join(version);
        std::fs::create_dir_all(&home).expect("home");
        let toolchain = Toolchain::new(
            python.clone(),
            None,
            Version::parse(version).expect("version"),
            Arch::host(),
            home,
            ToolchainSource::Manual,
        );
        ids.push(registry.add(toolchain).expect("added").id);
    }
    std::fs::create_dir_all(&project).expect("project");
    registry.set_default(&ids[0]).expect("default");
    let used = |own| {
        let providers = Fake {
            providers: vec![("python", vec!["*.py"])],
            own,
        };
        let status = status(&registry, &providers, &project, &python).expect("status");
        assert_eq!(status.toolchains.len(), 2);
        let used = status.used.expect("used");
        (used.version, used.id, used.reason)
    };
    let id = |index: usize| Some(ids[index].clone());
    assert_eq!(used(None), ("3.12.1".into(), id(0), Reason::Default));
    assert_eq!(used(Some("3.12.1")).2, Reason::Default);
    assert_eq!(
        used(Some("3.13.0")),
        ("3.13.0".into(), id(1), Reason::Found)
    );
    assert_eq!(used(Some("3.9.6")), ("3.9.6".into(), None, Reason::Found));
    choose(&registry, &project, &python, Some(&ids[1])).expect("chosen");
    assert_eq!(
        used(Some("3.9.6")),
        ("3.13.0".into(), id(1), Reason::Chosen)
    );
}
