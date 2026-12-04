use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use devforge_settings::Settings;
use devforge_vfs::VfsPath;
use devforge_workspace::{EntitySource, Module};

use super::{AppConfig, Application, LIFECYCLE, LifecycleEvent, PROJECT_MODEL_CHANGED};

fn config(dir: &std::path::Path) -> AppConfig {
    AppConfig {
        data_dir: dir.join("data"),
        version: "0.1.0".into(),
        max_parallel_tasks: 2,
    }
}

fn module(name: &str) -> Module {
    Module {
        name: name.into(),
        source: EntitySource::new("maven"),
        kind: "java".into(),
        content_roots: Vec::new(),
        dependencies: Vec::new(),
        sdk: None,
        properties: BTreeMap::new(),
    }
}

#[test]
fn opens_projects_with_isolated_scopes_and_publishes_lifecycle() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root_dir = dir.path().join("shop");
    std::fs::create_dir(&root_dir).expect("mkdir");
    let root = VfsPath::from_local(&root_dir).expect("absolute");

    let app = Application::start(config(dir.path())).expect("start");
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&events);
    let listener = app.scope.child("listener");
    app.bus
        .subscribe(&LIFECYCLE, &listener, move |event| {
            sink.lock().expect("lock").push(event.clone());
        })
        .expect("subscribe");

    let project = app.open_project(&root).expect("open");
    assert!(Arc::ptr_eq(
        &project,
        &app.open_project(&root).expect("again")
    ));
    assert_eq!(project.model().name, "shop");
    assert!(
        project.services.get::<Arc<Settings>>().is_ok(),
        "falls back to app services"
    );

    let changes = Arc::new(Mutex::new(0));
    let counter = Arc::clone(&changes);
    project
        .bus
        .subscribe(&PROJECT_MODEL_CHANGED, &project.scope, move |_| {
            *counter.lock().expect("lock") += 1;
        })
        .expect("subscribe");
    let diff = project
        .update_model(|builder| {
            builder.put_module(module("shop-api"));
            Ok(())
        })
        .expect("update");
    assert_eq!(diff.added_modules, ["shop-api"]);
    assert_eq!(*changes.lock().expect("lock"), 1);

    let report = app.close_project(project.id).expect("close");
    assert!(report.is_clean(), "{report:?}");
    assert!(project.scope.is_disposed());
    assert!(app.open_projects().is_empty());

    let kinds: Vec<String> = events
        .lock()
        .expect("lock")
        .iter()
        .map(|event| match event {
            LifecycleEvent::Started { .. } => "started",
            LifecycleEvent::ProjectOpened { .. } => "opened",
            LifecycleEvent::ProjectClosing { .. } => "closing",
            LifecycleEvent::ProjectClosed { .. } => "closed",
            LifecycleEvent::ShuttingDown => "shutdown",
        })
        .map(String::from)
        .collect();
    assert_eq!(kinds, ["opened", "closing", "closed"]);
    assert!(app.shutdown().is_clean());
    assert_eq!(
        app.open_project(&root).expect_err("down").code(),
        "app.shut-down"
    );
}

#[test]
fn reopening_restores_the_cached_model() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root_dir = dir.path().join("shop");
    std::fs::create_dir(&root_dir).expect("mkdir");
    let root = VfsPath::from_local(&root_dir).expect("absolute");
    {
        let app = Application::start(config(dir.path())).expect("start");
        let project = app.open_project(&root).expect("open");
        project
            .update_model(|builder| {
                builder.put_module(module("shop-api"));
                Ok(())
            })
            .expect("update");
        app.shutdown();
    }
    let app = Application::start(config(dir.path())).expect("restart");
    let project = app.open_project(&root).expect("open");
    assert!(project.model().modules.contains_key("shop-api"));
}

#[test]
fn rejects_files_as_project_roots() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("pom.xml");
    std::fs::write(&file, "<project/>").expect("write");
    let app = Application::start(config(dir.path())).expect("start");
    let error = app
        .open_project(&VfsPath::from_local(&file).expect("absolute"))
        .expect_err("file");
    assert_eq!(error.code(), "project.root.not-a-directory");
    assert_eq!(
        app.close_project(devforge_base::ProjectId::new(99))
            .expect_err("unknown")
            .code(),
        "project.not-open"
    );
}

#[test]
fn untrusted_projects_run_in_restricted_mode() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root_dir = dir.path().join("downloaded");
    std::fs::create_dir(&root_dir).expect("mkdir");
    let root = VfsPath::from_local(&root_dir).expect("absolute");
    let app = Application::start(config(dir.path())).expect("start");
    let project = app.open_project(&root).expect("open");

    assert!(!project.is_trusted());
    assert_eq!(
        project
            .require_trust("maven.import")
            .expect_err("restricted")
            .code(),
        "trust.required"
    );
    app.trust
        .trust(&VfsPath::from_local(dir.path()).expect("absolute"))
        .expect("trust parent");
    assert_eq!(app.refresh_trust().expect("refresh"), [project.id]);
    project.require_trust("maven.import").expect("trusted now");
}
