use std::collections::BTreeMap;
use std::sync::Arc;

use devforge_base::ProjectId;
use devforge_vfs::VfsPath;

use super::{ProjectBuilder, ProjectDiff};
use crate::model::{EntitySource, Library, Module, Project, SdkRef};

fn module(name: &str, source: &str, kind: &str) -> Module {
    Module {
        name: name.into(),
        source: EntitySource::new(source),
        kind: kind.into(),
        content_roots: Vec::new(),
        dependencies: Vec::new(),
        sdk: None,
        properties: BTreeMap::new(),
    }
}

fn library(name: &str, source: &str) -> Library {
    Library {
        name: name.into(),
        source: EntitySource::new(source),
        classes: Vec::new(),
        sources: Vec::new(),
        docs: Vec::new(),
        coordinates: None,
    }
}

fn base() -> Project {
    let mut builder = ProjectBuilder::new(&Project::new(
        ProjectId::new(1),
        "shop",
        VfsPath::parse("file:///shop").expect("valid"),
    ));
    builder
        .put_module(module("api", "maven", "java"))
        .put_module(module("web", "maven", "java"))
        .put_module(module("scripts", "manual", "generic"))
        .put_library(library("slf4j", "maven"));
    builder.build().0
}

#[test]
fn reimport_replaces_only_its_own_source_and_reports_the_diff() {
    let before = base();
    let mut builder = ProjectBuilder::new(&before);
    builder
        .replace_source(
            &EntitySource::new("maven"),
            vec![
                module("api", "maven", "java"),
                module("web", "maven", "java-web"),
                module("core", "maven", "java"),
            ],
            vec![library("jackson", "maven")],
        )
        .expect("no conflict");
    let (after, diff) = builder.build();

    assert_eq!(
        diff,
        ProjectDiff {
            added_modules: vec!["core".into()],
            removed_modules: Vec::new(),
            changed_modules: vec!["web".into()],
            added_libraries: vec!["jackson".into()],
            removed_libraries: vec!["slf4j".into()],
            changed_libraries: Vec::new(),
            sdk_changed: false,
        }
    );
    assert!(
        after.modules.contains_key("scripts"),
        "manual module untouched"
    );
    assert!(
        Arc::ptr_eq(&before.modules["api"], &after.modules["api"]),
        "unchanged entities keep their Arc"
    );
}

#[test]
fn refuses_to_take_over_entities_of_another_source() {
    let before = base();
    let mut builder = ProjectBuilder::new(&before);
    let error = builder
        .replace_source(
            &EntitySource::new("gradle"),
            vec![module("api", "gradle", "java")],
            Vec::new(),
        )
        .expect_err("conflict");
    assert_eq!(error.code(), "workspace.entity.conflict");
    let (after, diff) = builder.build();
    assert!(diff.is_empty());
    assert_eq!(after, before);
}

#[test]
fn removing_a_source_drops_its_entities() {
    let before = base();
    let mut builder = ProjectBuilder::new(&before);
    builder.remove_source(&EntitySource::new("maven"));
    let (after, diff) = builder.build();
    assert_eq!(after.modules.keys().collect::<Vec<_>>(), vec!["scripts"]);
    assert_eq!(
        diff.removed_modules,
        vec!["api".to_string(), "web".to_string()]
    );
    assert_eq!(diff.removed_libraries, vec!["slf4j".to_string()]);
}

#[test]
fn tracks_sdk_changes() {
    let mut builder = ProjectBuilder::new(&base());
    builder.set_sdk(Some(SdkRef {
        kind: "jdk".into(),
        name: "temurin-21".into(),
    }));
    let (_, diff) = builder.build();
    assert!(diff.sdk_changed);
    assert!(ProjectDiff::between(&base(), &base()).is_empty());
}
