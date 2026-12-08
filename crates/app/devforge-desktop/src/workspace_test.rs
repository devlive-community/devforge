use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use devforge_base::{Error, PluginId};
use devforge_protocol::{Frame, Message, decode, in_proc_pair};
use devforge_store::Store;
use devforge_workspace::{EntitySource, ProjectDiff};
use serde_json::{Value, json};

use super::{CHANGED, ImporterDef, PROJECT_IMPORTER_POINT, Workspaces, importer_def};

fn plugin() -> PluginId {
    PluginId::parse("com.example.sample").expect("id")
}

fn importer(patterns: &[&str], watch: &[&str]) -> ImporterDef {
    ImporterDef {
        plugin: plugin(),
        id: "sample".into(),
        implementation: "importer".into(),
        patterns: patterns.iter().map(|p| p.to_string()).collect(),
        watch: watch.iter().map(|p| p.to_string()).collect(),
    }
}

fn module(name: &str) -> Value {
    json!({ "name": name, "kind": "java", "contentRoots": [], "dependencies": [] })
}

/// An importer answering with modules named as `answers` holds, failing when it holds `None`.
fn answering(
    workspaces: &Workspaces,
    answers: Arc<Mutex<Option<Vec<&'static str>>>>,
) -> Arc<AtomicUsize> {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&calls);
    workspaces.set_caller(move |plugin, implementation, method, args| {
        counted.fetch_add(1, Ordering::SeqCst);
        assert_eq!(plugin.as_str(), "com.example.sample");
        assert_eq!((implementation, method), ("importer", "import"));
        assert!(args["project"].is_string());
        match answers.lock().expect("answers").clone() {
            Some(names) => Ok(json!({
                "modules": names.iter().map(|n| module(n)).collect::<Vec<_>>(),
                "libraries": [{ "name": "lib", "coordinates": "g:a:1" }],
                "sdk": { "kind": "jdk", "name": "21" },
            })),
            None => Err(Error::new("sample.broken")),
        }
    });
    calls
}

#[test]
fn a_contribution_names_its_code_and_files() {
    let parsed = importer_def(
        &plugin(),
        &json!({"id": "sample", "impl": "importer", "patterns": ["a.build"], "watch": ["**/a.build"]}),
    )
    .expect("valid");
    assert_eq!(parsed, importer(&["a.build"], &["**/a.build"]));
    let error = importer_def(
        &plugin(),
        &json!({"id": "manual", "impl": "x", "patterns": []}),
    )
    .expect_err("reserved");
    assert_eq!(error.code(), "plugin.contribution.invalid");
    assert_eq!(
        PROJECT_IMPORTER_POINT,
        "org.devlive.devforge.platform.projectImporter"
    );
}

#[test]
fn an_open_project_is_imported_by_the_importers_whose_files_it_has() {
    let dir = tempfile::tempdir().expect("temp");
    let workspaces = Workspaces::new(None).expect("workspaces");
    workspaces.add(importer(&["sample.build"], &[]));
    let answers = Arc::new(Mutex::new(Some(vec!["app", "core"])));
    let calls = answering(&workspaces, Arc::clone(&answers));

    // No build file: nobody is asked.
    workspaces.open(dir.path());
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    let info = workspaces.get(dir.path()).expect("open");
    assert!(info.project.modules.is_empty() && info.importers.is_empty());

    std::fs::write(dir.path().join("sample.build"), "").expect("write");
    workspaces.import(dir.path());
    let info = workspaces.get(dir.path()).expect("open");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        info.project.modules.keys().collect::<Vec<_>>(),
        ["app", "core"]
    );
    assert_eq!(
        info.project.modules["app"].source,
        EntitySource::new("sample")
    );
    assert_eq!(
        info.project.libraries["lib"].source,
        EntitySource::new("sample")
    );
    assert_eq!(
        info.project.sdk.as_ref().map(|s| s.name.as_str()),
        Some("21")
    );
    assert_eq!(info.importers[0].error, None);
    assert!(!info.importing);
}

#[test]
fn a_failed_import_keeps_the_last_entities_and_a_gone_importer_drops_them() {
    let dir = tempfile::tempdir().expect("temp");
    std::fs::write(dir.path().join("sample.build"), "").expect("write");
    let workspaces = Workspaces::new(None).expect("workspaces");
    workspaces.add(importer(&["sample.build"], &[]));
    let answers = Arc::new(Mutex::new(Some(vec!["app"])));
    let _calls = answering(&workspaces, Arc::clone(&answers));
    workspaces.open(dir.path());

    *answers.lock().expect("answers") = None;
    workspaces.import(dir.path());
    let info = workspaces.get(dir.path()).expect("open");
    assert!(info.project.modules.contains_key("app"));
    assert_eq!(info.importers[0].error.as_deref(), Some("sample.broken"));

    workspaces.remove_plugin(&plugin());
    workspaces.import(dir.path());
    let info = workspaces.get(dir.path()).expect("open");
    assert!(info.project.modules.is_empty() && info.project.libraries.is_empty());
    assert!(info.importers.is_empty());
}

#[test]
fn changes_reach_sessions_and_the_hook_and_the_model_outlives_the_run() {
    let dir = tempfile::tempdir().expect("temp");
    std::fs::write(dir.path().join("sample.build"), "").expect("write");
    let store = Arc::new(Store::in_memory().expect("store"));
    let workspaces = Workspaces::new(Some(Arc::clone(&store))).expect("workspaces");
    workspaces.add(importer(&["*.build"], &[]));
    let _calls = answering(&workspaces, Arc::new(Mutex::new(Some(vec!["app"]))));
    let diffs: Arc<Mutex<Vec<ProjectDiff>>> = Arc::default();
    let seen = Arc::clone(&diffs);
    workspaces.on_changed(move |_root, diff| seen.lock().expect("diffs").push(diff.clone()));
    let (page, core) = in_proc_pair();
    workspaces.listen(core);

    workspaces.open(dir.path());
    assert_eq!(diffs.lock().expect("diffs")[0].added_modules, ["app"]);
    let Ok(Some(Frame::Text(text))) = page.recv_frame(Some(Duration::from_secs(1))) else {
        panic!("no notification");
    };
    let Message::Notification { method, params } = decode(&text).expect("decode") else {
        panic!("not a notification");
    };
    assert_eq!(method, CHANGED);
    assert_eq!(params["diff"]["addedModules"], json!(["app"]));

    // The same answer again changes nothing and tells no plugin.
    workspaces.import(dir.path());
    assert_eq!(diffs.lock().expect("diffs").len(), 1);

    // A later run starts from the cached model before any importer answers.
    let later = Workspaces::new(Some(store)).expect("workspaces");
    later.add(importer(&["*.build"], &[]));
    later.set_caller(|_, _, _, _| Err(Error::new("not.yet")));
    later.open(dir.path());
    assert!(
        later
            .get(dir.path())
            .expect("open")
            .project
            .modules
            .contains_key("app")
    );
}

#[test]
fn saving_a_watched_file_names_its_project() {
    let dir = tempfile::tempdir().expect("temp");
    let workspaces = Workspaces::new(None).expect("workspaces");
    workspaces.add(importer(&["sample.build"], &["**/sample.build"]));
    workspaces.set_caller(|_, _, _, _| Ok(json!({})));
    workspaces.open(dir.path());
    let root = dir.path().to_path_buf();
    assert_eq!(
        workspaces.affected_by(&root.join("sample.build")),
        std::slice::from_ref(&root)
    );
    assert_eq!(
        workspaces.affected_by(&root.join("a/b/sample.build")),
        std::slice::from_ref(&root)
    );
    assert!(workspaces.affected_by(&root.join("other.txt")).is_empty());
    assert!(
        workspaces
            .affected_by(Path::new("/elsewhere/sample.build"))
            .is_empty()
    );
}

#[test]
fn plugins_read_a_model_by_its_project() {
    let dir = tempfile::tempdir().expect("temp");
    let workspaces = Arc::new(Workspaces::new(None).expect("workspaces"));
    workspaces.open(dir.path());
    let answer = workspaces
        .plugin_request(&plugin(), "workspace/get", json!({ "project": dir.path() }))
        .expect("get");
    assert_eq!(answer["project"]["modules"], json!({}));
    let unknown = workspaces
        .plugin_request(
            &plugin(),
            "workspace/get",
            json!({ "project": "/not/open" }),
        )
        .expect("get");
    assert_eq!(unknown, Value::Null);
    let error = workspaces
        .plugin_request(&plugin(), "workspace/set", json!({}))
        .expect_err("unknown");
    assert_eq!(error.code(), "process.rpc.method-not-found");
}

#[test]
fn an_importer_asks_for_its_project_to_be_imported_again() {
    let dir = tempfile::tempdir().expect("temp");
    std::fs::write(dir.path().join("sample.build"), "").expect("write");
    let workspaces = Arc::new(Workspaces::new(None).expect("workspaces"));
    workspaces.add(importer(&["sample.build"], &[]));
    let answers = Arc::new(Mutex::new(Some(vec!["app"])));
    let calls = answering(&workspaces, Arc::clone(&answers));
    workspaces.open(dir.path());
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // It learned more in the background.
    *answers.lock().expect("answers") = Some(vec!["app", "core"]);
    let answer = workspaces
        .plugin_request(
            &plugin(),
            "workspace/reimport",
            json!({ "project": dir.path() }),
        )
        .expect("reimport");
    assert_eq!(answer, Value::Null);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while workspaces
        .get(dir.path())
        .is_some_and(|info| info.project.modules.len() < 2)
    {
        assert!(std::time::Instant::now() < deadline, "not imported again");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(calls.load(Ordering::SeqCst), 2);

    // Only a plugin with an importer may ask.
    let stranger = PluginId::parse("com.example.other").expect("id");
    let error = workspaces
        .plugin_request(
            &stranger,
            "workspace/reimport",
            json!({ "project": dir.path() }),
        )
        .expect_err("not an importer");
    assert_eq!(error.code(), "workspace.not-importer");
}
