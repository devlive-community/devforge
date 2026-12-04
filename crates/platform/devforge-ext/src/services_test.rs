use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use devforge_base::{Error, PluginId};

use super::ServiceContainer;
use crate::Scope;

fn plugin(name: &str) -> PluginId {
    PluginId::parse(&format!("org.devlive.devforge.{name}")).expect("valid")
}

#[derive(Debug)]
struct Settings {
    indent: usize,
}

struct Formatter {
    settings: Arc<Settings>,
}

#[test]
fn creates_lazily_once_and_resolves_dependencies() {
    let app = Scope::root("app");
    let container = ServiceContainer::new("app", Arc::clone(&app), None);
    let created = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&created);
    let owner = app.child("platform");
    container
        .register::<Settings, _>(&PluginId::platform(), &owner, move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(Settings { indent: 4 })
        })
        .expect("register");
    container
        .register::<Formatter, _>(&plugin("java"), &owner, |services| {
            Ok(Formatter {
                settings: services.get::<Settings>()?,
            })
        })
        .expect("register");
    assert_eq!(created.load(Ordering::SeqCst), 0, "lazy");

    let formatter = container.get::<Formatter>().expect("formatter");
    assert_eq!(formatter.settings.indent, 4);
    let again = container.get::<Formatter>().expect("formatter");
    assert!(Arc::ptr_eq(&formatter, &again));
    assert_eq!(created.load(Ordering::SeqCst), 1);
    assert!(container.descriptors().iter().all(|d| d.created));
}

#[test]
fn project_containers_override_and_fall_back() {
    let app_scope = Scope::root("app");
    let app = ServiceContainer::new("app", Arc::clone(&app_scope), None);
    let project = ServiceContainer::new(
        "project",
        app_scope.child("project"),
        Some(Arc::clone(&app)),
    );
    app.register::<Settings, _>(&PluginId::platform(), &app_scope, |_| {
        Ok(Settings { indent: 4 })
    })
    .expect("app");
    assert_eq!(project.get::<Settings>().expect("fallback").indent, 4);

    project
        .register::<Settings, _>(&PluginId::platform(), &app_scope, |_| {
            Ok(Settings { indent: 2 })
        })
        .expect("project");
    assert_eq!(project.get::<Settings>().expect("override").indent, 2);
    assert_eq!(app.get::<Settings>().expect("app").indent, 4);
}

#[derive(Debug)]
struct A;
#[derive(Debug)]
struct B;

#[test]
fn reports_cycles_and_missing_services() {
    let scope = Scope::root("app");
    let container = ServiceContainer::new("app", Arc::clone(&scope), None);
    container
        .register::<A, _>(&plugin("a"), &scope, |services| {
            services.get::<B>()?;
            Ok(A)
        })
        .expect("a");
    container
        .register::<B, _>(&plugin("b"), &scope, |services| {
            services.get::<A>()?;
            Ok(B)
        })
        .expect("b");
    let error = container.get::<A>().expect_err("cycle");
    assert_eq!(error.code(), "service.creation-failed");
    let mut root: &Error = &error;
    while let Some(cause) = root.cause() {
        root = cause;
    }
    assert_eq!(root.code(), "service.cycle");

    assert_eq!(
        container.get::<Settings>().expect_err("missing").code(),
        "service.not-registered"
    );
    assert_eq!(
        container
            .register::<A, _>(&plugin("c"), &scope, |_| Ok(A))
            .expect_err("duplicate")
            .code(),
        "service.duplicate"
    );
}

#[test]
fn unloading_the_plugin_drops_its_services() {
    let app = Scope::root("app");
    let container = ServiceContainer::new("app", Arc::clone(&app), None);
    let plugin_scope = app.child("java");
    container
        .register::<Settings, _>(&plugin("java"), &plugin_scope, |_| {
            Ok(Settings { indent: 4 })
        })
        .expect("register");
    let instance = container.get::<Settings>().expect("get");
    plugin_scope.track("settings", &instance);
    drop(instance);

    assert!(plugin_scope.dispose().is_clean(), "instance released");
    assert_eq!(
        container.get::<Settings>().expect_err("gone").code(),
        "service.not-registered"
    );

    app.dispose();
    assert_eq!(
        container
            .register::<Settings, _>(&plugin("java"), &app, |_| Ok(Settings { indent: 1 }))
            .expect_err("disposed")
            .code(),
        "service.container.disposed"
    );
}
