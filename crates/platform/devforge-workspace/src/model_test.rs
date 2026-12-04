use std::collections::BTreeMap;
use std::sync::Arc;

use devforge_base::ProjectId;
use devforge_vfs::VfsPath;
use serde_json::json;

use super::*;

fn p(path: &str) -> VfsPath {
    VfsPath::parse(&format!("file:///work/shop{path}")).expect("valid")
}

fn source(path: &str, kind: SourceRootKind) -> SourceRoot {
    SourceRoot {
        path: p(path),
        kind,
        package_prefix: String::new(),
        generated: false,
    }
}

fn module(name: &str, root: &str, deps: Vec<Dependency>) -> Module {
    Module {
        name: name.into(),
        source: EntitySource::new("maven"),
        kind: "java".into(),
        content_roots: vec![ContentRoot {
            path: p(root),
            source_roots: vec![
                source(&format!("{root}/src/main/java"), SourceRootKind::Main),
                source(&format!("{root}/src/test/java"), SourceRootKind::Test),
            ],
            excluded: vec![p(&format!("{root}/target"))],
        }],
        dependencies: deps,
        sdk: None,
        properties: BTreeMap::from([("java".into(), json!({ "languageLevel": "21" }))]),
    }
}

fn dep(target: DependencyTarget) -> Dependency {
    Dependency {
        target,
        scope: DependencyScope::Compile,
        exported: false,
    }
}

fn shop() -> Project {
    let mut project = Project::new(ProjectId::new(1), "shop", p(""));
    project.sdk = Some(SdkRef {
        kind: "jdk".into(),
        name: "temurin-21".into(),
    });
    project.libraries.insert(
        "maven:org.slf4j:slf4j-api:2.0.16".into(),
        Arc::new(Library {
            name: "maven:org.slf4j:slf4j-api:2.0.16".into(),
            source: EntitySource::new("maven"),
            classes: vec![VfsPath::parse("jar:///m2/slf4j-api.jar!/").expect("valid")],
            sources: Vec::new(),
            docs: Vec::new(),
            coordinates: Some("org.slf4j:slf4j-api:2.0.16".into()),
        }),
    );
    let parent = module("shop", "", Vec::new());
    let api = module(
        "shop-api",
        "/api",
        vec![
            dep(DependencyTarget::Sdk),
            dep(DependencyTarget::Library(
                "maven:org.slf4j:slf4j-api:2.0.16".into(),
            )),
        ],
    );
    let web = module(
        "shop-web",
        "/web",
        vec![dep(DependencyTarget::Module("shop-api".into()))],
    );
    for m in [parent, api, web] {
        project.modules.insert(m.name.clone(), Arc::new(m));
    }
    project
}

#[test]
fn a_consistent_project_validates_cleanly() {
    assert!(shop().validate().is_empty());
}

#[test]
fn locates_files_in_the_innermost_module_and_source_root() {
    let project = shop();
    let (module, root) = project
        .locate(&p("/web/src/main/java/shop/App.java"))
        .expect("owned");
    assert_eq!(module.name, "shop-web");
    assert_eq!(root.expect("source root").kind, SourceRootKind::Main);

    let (module, root) = project.locate(&p("/pom.xml")).expect("owned");
    assert_eq!(module.name, "shop");
    assert!(root.is_none());

    assert!(
        project.locate(&p("/api/target/classes/A.class")).is_none(),
        "excluded"
    );
    assert!(
        project
            .locate(&VfsPath::parse("file:///elsewhere/A.java").expect("valid"))
            .is_none()
    );
}

#[test]
fn modules_inherit_the_project_sdk() {
    let project = shop();
    let module = &project.modules["shop-api"];
    assert_eq!(project.sdk_of(module).expect("sdk").name, "temurin-21");
}

#[test]
fn reports_inconsistencies_with_codes() {
    let mut project = shop();
    let mut broken = module(
        "broken",
        "/broken",
        vec![
            dep(DependencyTarget::Module("missing".into())),
            dep(DependencyTarget::Library("nope".into())),
            dep(DependencyTarget::Module("broken".into())),
        ],
    );
    broken.content_roots[0]
        .source_roots
        .push(source("/api/src/main/java", SourceRootKind::Main));
    project.modules.insert("broken".into(), Arc::new(broken));

    let mut codes: Vec<_> = project
        .validate()
        .iter()
        .map(|error| error.code().to_string())
        .collect();
    codes.sort();
    assert_eq!(
        codes,
        vec![
            "workspace.dependency.self",
            "workspace.dependency.unresolved",
            "workspace.dependency.unresolved",
            "workspace.source-root.duplicate",
            "workspace.source-root.outside-content-root",
        ]
    );
}

#[test]
fn round_trips_through_json() {
    let project = shop();
    let json = serde_json::to_string(&project).expect("serialize");
    let back: Project = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(back, project);
    assert!(json.contains(r#""kind":"library""#));
}
