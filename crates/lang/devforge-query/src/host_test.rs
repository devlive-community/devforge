use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::{Arc, mpsc};
use std::thread::LocalKey;
use std::time::Duration;

use devforge_base::{FileId, ProjectId};
use devforge_vfs::{Vfs, VfsChangeSet, VfsPath};
use devforge_workspace::{
    ContentRoot, Dependency, DependencyScope, DependencyTarget, EntitySource, Module, Project,
    SdkRef, SourceRoot, SourceRootKind,
};

use super::QueryHost;
use crate::{Db, LineIndex, ModuleName, SourceFile, dependencies, line_index, locate};

fn p(path: &str) -> VfsPath {
    VfsPath::parse(&format!("file:///work{path}")).expect("valid")
}

fn text(value: &str) -> Option<Arc<str>> {
    Some(Arc::from(value))
}

#[test]
fn a_line_index_turns_offsets_into_lines_and_back() {
    let index = LineIndex::new("ab\ncd\n\nef");
    assert_eq!(index.lines(), 4);
    assert_eq!(index.line_col(0), (0, 0));
    assert_eq!(index.line_col(2), (0, 2));
    assert_eq!(index.line_col(3), (1, 0));
    assert_eq!(index.line_col(6), (2, 0));
    assert_eq!(index.line_col(9), (3, 2));
    assert_eq!(index.line_col(99), (3, 2), "past the end is at the end");
    assert_eq!(index.offset(1, 1), Some(4));
    assert_eq!(
        index.offset(1, 9),
        Some(5),
        "past the end of the line is at its end"
    );
    assert_eq!(index.offset(3, 2), Some(9));
    assert_eq!(index.offset(4, 0), None);
    assert_eq!(LineIndex::new("").lines(), 1);
}

// Per thread: tests run side by side, and queries run on the thread that asks them.
thread_local! {
    static WORDS_RUNS: Cell<usize> = const { Cell::new(0) };
    static MODULE_RUNS: Cell<usize> = const { Cell::new(0) };
}

/// The words of a file's text, counting its runs.
#[salsa::tracked(returns(copy))]
fn words(db: &dyn Db, file: SourceFile) -> usize {
    WORDS_RUNS.set(WORDS_RUNS.get() + 1);
    file.text(db)
        .as_deref()
        .map_or(0, |t| t.split_whitespace().count())
}

/// The module of a file, counting its runs.
#[salsa::tracked(returns(clone))]
fn module_of(db: &dyn Db, file: SourceFile) -> Option<String> {
    MODULE_RUNS.set(MODULE_RUNS.get() + 1);
    locate(db, file).as_ref().map(|l| l.module.clone())
}

fn module(name: &str, deps: Vec<Dependency>) -> Module {
    Module {
        name: name.into(),
        source: EntitySource::new("test"),
        kind: "java".into(),
        content_roots: vec![ContentRoot {
            path: p(&format!("/{name}")),
            source_roots: vec![SourceRoot {
                path: p(&format!("/{name}/src")),
                kind: SourceRootKind::Main,
                package_prefix: String::new(),
                generated: false,
            }],
            excluded: vec![p(&format!("/{name}/target"))],
        }],
        dependencies: deps,
        sdk: None,
        properties: BTreeMap::new(),
    }
}

fn on(target: DependencyTarget, exported: bool) -> Dependency {
    Dependency {
        target,
        scope: DependencyScope::Compile,
        exported,
    }
}

fn project(modules: Vec<Module>) -> Arc<Project> {
    let mut project = Project::new(ProjectId::new(1), "shop", p(""));
    project.sdk = Some(SdkRef {
        kind: "jdk".into(),
        name: "21".into(),
    });
    for module in modules {
        project
            .modules
            .insert(module.name.clone(), Arc::new(module));
    }
    Arc::new(project)
}

#[test]
fn queries_run_again_only_when_what_they_read_changed() {
    let mut host = QueryHost::default();
    host.set_project(Some(project(vec![module("app", Vec::new())])));
    let file = host.set_file(FileId::new(1), p("/app/src/A.java"), text("class A {}"));
    let runs = |counter: &'static LocalKey<Cell<usize>>| counter.get();
    let (words_before, module_before) = (runs(&WORDS_RUNS), runs(&MODULE_RUNS));
    assert_eq!(words(host.db(), file), 3);
    assert_eq!(module_of(host.db(), file).as_deref(), Some("app"));
    assert_eq!(runs(&WORDS_RUNS), words_before + 1);
    assert_eq!(runs(&MODULE_RUNS), module_before + 1);

    // The same text: nothing runs again.
    host.set_file(FileId::new(1), p("/app/src/A.java"), text("class A {}"));
    assert_eq!(words(host.db(), file), 3);
    assert_eq!(runs(&WORDS_RUNS), words_before + 1);

    // Another text: what reads it runs again, what reads the path and the project does not.
    host.set_file(
        FileId::new(1),
        p("/app/src/A.java"),
        text("class A { int x; }"),
    );
    assert_eq!(words(host.db(), file), 6);
    assert_eq!(module_of(host.db(), file).as_deref(), Some("app"));
    assert_eq!(runs(&WORDS_RUNS), words_before + 2);
    assert_eq!(
        runs(&MODULE_RUNS),
        module_before + 1,
        "a text change passes it by"
    );

    // Another project: the module is found again.
    host.set_project(Some(project(vec![module("other", Vec::new())])));
    assert_eq!(module_of(host.db(), file), None);
    assert_eq!(runs(&MODULE_RUNS), module_before + 2);
    assert_eq!(line_index(host.db(), file).lines(), 1);
}

#[test]
fn files_are_located_in_modules_and_source_roots() {
    let mut host = QueryHost::default();
    let source = host.set_file(FileId::new(1), p("/app/src/A.java"), None);
    let built = host.set_file(FileId::new(2), p("/app/target/A.class"), None);
    let outside = host.set_file(FileId::new(3), p("/elsewhere/B.java"), None);
    assert_eq!(*locate(host.db(), source), None, "no project yet");
    host.set_project(Some(project(vec![module("app", Vec::new())])));
    let found = locate(host.db(), source).clone().expect("in app");
    assert_eq!(found.module, "app");
    assert_eq!(
        found.source_root.map(|r| r.kind),
        Some(SourceRootKind::Main)
    );
    assert_eq!(*locate(host.db(), built), None, "excluded");
    assert_eq!(*locate(host.db(), outside), None);
}

#[test]
fn a_module_sees_its_dependencies_and_what_they_export() {
    let mut host = QueryHost::default();
    let lib = |name: &str| DependencyTarget::Library(name.into());
    let module_on = |name: &str| DependencyTarget::Module(name.into());
    let mut core = module(
        "core",
        vec![on(lib("slf4j"), true), on(lib("guava"), false)],
    );
    core.sdk = Some(SdkRef {
        kind: "jdk".into(),
        name: "17".into(),
    });
    host.set_project(Some(project(vec![
        core,
        module(
            "api",
            vec![on(module_on("core"), true), on(lib("jackson"), false)],
        ),
        module(
            "app",
            vec![
                on(module_on("api"), false),
                on(module_on("missing"), false),
                on(DependencyTarget::Sdk, false),
            ],
        ),
        module("cycle", vec![on(module_on("cycle"), true)]),
    ])));
    let db = host.db();
    let seen = |name: &str| dependencies(db, ModuleName::new(db, name.to_string())).clone();
    let app = seen("app");
    assert_eq!(app.modules, ["api", "core"], "api exports core");
    assert_eq!(app.libraries, ["slf4j"], "core exports slf4j alone");
    assert_eq!(
        app.sdk.map(|s| s.name).as_deref(),
        Some("21"),
        "the project's"
    );
    let core = seen("core");
    assert_eq!(core.libraries, ["slf4j", "guava"]);
    assert_eq!(core.sdk.map(|s| s.name).as_deref(), Some("17"));
    assert!(seen("cycle").modules.is_empty());
    assert_eq!(seen("nothing"), Default::default());
}

#[test]
fn changes_on_disk_come_in_through_the_vfs() {
    let dir = tempfile::tempdir().expect("temp");
    let vfs = Vfs::new();
    let local = |name: &str| VfsPath::from_local(&dir.path().join(name)).expect("path");
    std::fs::write(dir.path().join("a.txt"), "one two").expect("write");
    std::fs::write(dir.path().join("b.bin"), b"\x00\x01").expect("write");
    let mut host = QueryHost::default();
    host.apply_changes(
        &vfs,
        &VfsChangeSet {
            created: vec![local("a.txt"), local("b.bin")],
            ..VfsChangeSet::default()
        },
    );
    let a = host.file(vfs.file_id(&local("a.txt"))).expect("known");
    let b = host.file(vfs.file_id(&local("b.bin"))).expect("known");
    assert_eq!(a.text(host.db()).as_deref(), Some("one two"));
    assert_eq!(*b.text(host.db()), None, "binary");

    std::fs::write(dir.path().join("a.txt"), "three").expect("write");
    host.apply_changes(
        &vfs,
        &VfsChangeSet {
            modified: vec![local("a.txt")],
            ..VfsChangeSet::default()
        },
    );
    assert_eq!(a.text(host.db()).as_deref(), Some("three"));
    host.apply_changes(
        &vfs,
        &VfsChangeSet {
            deleted: vec![local("a.txt")],
            ..VfsChangeSet::default()
        },
    );
    assert_eq!(*a.text(host.db()), None);
}

/// Runs until the revision it reads is cancelled.
#[salsa::tracked(returns(copy))]
fn endless(db: &dyn Db, file: SourceFile) -> usize {
    let _ = file.text(db);
    loop {
        db.unwind_if_revision_cancelled();
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn a_change_cancels_the_reads_in_progress() {
    let mut host = QueryHost::default();
    let file = host.set_file(FileId::new(1), p("/a.txt"), text("one"));
    let snapshot = host.snapshot();
    let (started, wait) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let result = snapshot.read(|db| {
            let _ = started.send(());
            endless(db, file)
        });
        drop(snapshot);
        result
    });
    wait.recv().expect("started");
    // Waits until the reader let its snapshot go.
    host.set_file(FileId::new(1), p("/a.txt"), text("two"));
    let error = reader.join().expect("joins").expect_err("cancelled");
    assert!(error.is_cancelled());
    let fresh = host.snapshot();
    let read = fresh.read(|db| words(db, file)).expect("reads");
    assert_eq!(read, 1);
}
