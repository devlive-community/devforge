use std::path::{Path, PathBuf};
use std::sync::Arc;

use devforge_base::PluginId;
use devforge_store::Store;
use serde_json::{Value, json};

use super::*;
use crate::documents::{Change, Documents};
use crate::settings::{HOT_EXIT, SettingsService};
use crate::testing::FakeShell;

struct Run {
    documents: Arc<Documents>,
    hot_exit: Arc<HotExit>,
    settings: Arc<SettingsService>,
}

/// One run of the application over `store`, with window `w1` showing `project`.
fn run(store: &Arc<Store>, project: &Path) -> Run {
    let shell = Arc::new(FakeShell::default());
    shell
        .projects
        .lock()
        .expect("projects")
        .insert("w1".into(), project.to_path_buf());
    let documents = Arc::new(Documents::new().expect("documents"));
    let platform = PluginId::parse("org.devlive.devforge.platform").expect("id");
    let settings = Arc::new(SettingsService::new(&platform, None).expect("settings"));
    let hot_exit = HotExit::new(
        Arc::clone(store),
        Arc::clone(&documents),
        shell as Arc<dyn Shell>,
        Arc::clone(&settings),
    )
    .expect("hot exit");
    Run {
        documents,
        hot_exit,
        settings,
    }
}

fn project() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("Main.java");
    std::fs::write(&file, "class Main {}\n").expect("write");
    (dir, file)
}

fn type_into(run: &Run, id: devforge_core::DocumentId, version: u64, text: &str) -> u64 {
    run.documents
        .edit(
            "w1",
            id,
            version,
            &[Change {
                from: 0,
                to: 0,
                insert: text.into(),
            }],
            None,
        )
        .expect("edit")
}

#[test]
fn unsaved_changes_come_back_in_the_next_run() {
    let store = Arc::new(Store::in_memory().expect("store"));
    let (dir, file) = project();
    let project_path = dir.path().to_string_lossy().into_owned();

    let first = run(&store, dir.path());
    let doc = first.documents.open("w1", &file).expect("open");
    type_into(&first, doc.id, doc.version, "// draft\n");
    first.hot_exit.flush();
    assert_eq!(
        first
            .hot_exit
            .session(&project_path)
            .expect("session")
            .unsaved,
        std::slice::from_ref(&doc.path)
    );
    // The application quits without saving.
    drop(first);

    let second = run(&store, dir.path());
    let again = second.documents.open("w1", &file).expect("open");
    assert_eq!(again.text, "// draft\nclass Main {}\n");
    assert!(again.dirty);
    // Undo goes back to the file.
    second.documents.undo(again.id).expect("undo");
    let undone = second.documents.get(again.id).expect("get");
    assert_eq!(undone.text, "class Main {}\n");
    assert_eq!(
        std::fs::read_to_string(&file).expect("file"),
        "class Main {}\n"
    );
    // Once saved, the backup goes.
    second.documents.save(again.id).expect("save");
    second.hot_exit.flush();
    assert!(
        second
            .hot_exit
            .session(&project_path)
            .expect("session")
            .unsaved
            .is_empty()
    );
}

#[test]
fn saving_or_closing_without_saving_drops_the_backup_but_closing_the_window_keeps_it() {
    let store = Arc::new(Store::in_memory().expect("store"));
    let (dir, file) = project();
    let project_path = dir.path().to_string_lossy().into_owned();
    let r = run(&store, dir.path());
    let unsaved = |r: &Run| {
        r.hot_exit
            .session(&project_path)
            .expect("session")
            .unsaved
            .len()
    };

    let doc = r.documents.open("w1", &file).expect("open");
    let version = type_into(&r, doc.id, doc.version, "a");
    r.hot_exit.flush();
    assert_eq!(unsaved(&r), 1);
    r.documents.save(doc.id).expect("save");
    r.hot_exit.flush();
    assert_eq!(unsaved(&r), 0);

    type_into(&r, doc.id, version, "b");
    r.hot_exit.flush();
    assert_eq!(unsaved(&r), 1);
    r.documents.close("w1", doc.id).expect("close");
    assert_eq!(unsaved(&r), 0, "closed without saving");

    let doc = r.documents.open("w1", &file).expect("open");
    type_into(&r, doc.id, doc.version, "c");
    r.hot_exit.flush();
    r.documents.window_closed("w1");
    assert_eq!(unsaved(&r), 1, "a closing window keeps its unsaved changes");
}

#[test]
fn turned_off_nothing_is_kept_or_restored() {
    let store = Arc::new(Store::in_memory().expect("store"));
    let (dir, file) = project();
    let project_path = dir.path().to_string_lossy().into_owned();
    let first = run(&store, dir.path());
    let doc = first.documents.open("w1", &file).expect("open");
    type_into(&first, doc.id, doc.version, "kept ");
    first.hot_exit.flush();
    drop(first);

    let second = run(&store, dir.path());
    second
        .settings
        .set(HOT_EXIT, Value::Bool(false))
        .expect("off");
    assert!(!second.hot_exit.enabled());
    let again = second.documents.open("w1", &file).expect("open");
    assert_eq!(again.text, "class Main {}\n");
    assert!(
        second
            .hot_exit
            .session(&project_path)
            .expect("session")
            .unsaved
            .is_empty()
    );
}

#[test]
fn the_editor_layout_is_kept_per_project() {
    let store = Arc::new(Store::in_memory().expect("store"));
    let (dir, _file) = project();
    let r = run(&store, dir.path());
    let empty = r.hot_exit.session("/elsewhere").expect("session");
    assert_eq!(empty.layout, Value::Null);
    let layout = json!({ "groups": [{ "tabs": ["/a"] }] });
    r.hot_exit.save_layout("/p", &layout).expect("save");
    r.hot_exit
        .save_layout("/p", &json!({ "v": 2 }))
        .expect("replace");
    assert_eq!(
        r.hot_exit.session("/p").expect("session").layout,
        json!({ "v": 2 })
    );
}

#[test]
fn a_views_state_is_kept_per_project_and_view() {
    let store = Arc::new(Store::in_memory().expect("store"));
    let (dir, _file) = project();
    let r = run(&store, dir.path());
    assert_eq!(
        r.hot_exit.view_state("/p", "files").expect("state"),
        Value::Null
    );
    let open = json!({ "files": { "expanded": ["/p/src", "/p/src/main"] } });
    r.hot_exit
        .save_view_state("/p", "files", &open)
        .expect("save");
    r.hot_exit
        .save_view_state("/q", "files", &json!({ "other": true }))
        .expect("save");
    // The next run reads it back; another project keeps its own.
    let next = run(&store, dir.path());
    assert_eq!(
        next.hot_exit.view_state("/p", "files").expect("state"),
        open
    );
    assert_eq!(
        next.hot_exit.view_state("/q", "files").expect("state"),
        json!({ "other": true })
    );
    // `null` forgets it; a state too large is refused.
    next.hot_exit
        .save_view_state("/p", "files", &Value::Null)
        .expect("forget");
    assert_eq!(
        next.hot_exit.view_state("/p", "files").expect("state"),
        Value::Null
    );
    let huge = json!({ "x": "a".repeat(MAX_VIEW_STATE) });
    let error = next
        .hot_exit
        .save_view_state("/p", "files", &huge)
        .expect_err("too large");
    assert_eq!(error.code(), "views.state-too-large");
}

#[test]
fn a_backup_is_not_dropped_while_its_document_is_opening() {
    let store = Arc::new(Store::in_memory().expect("store"));
    let (dir, file) = project();
    let project_path = dir.path().to_string_lossy().into_owned();
    let r = run(&store, dir.path());
    let doc = r.documents.open("w1", &file).expect("open");
    type_into(&r, doc.id, doc.version, "// draft\n");
    r.hot_exit.flush();
    r.documents.window_closed("w1");

    // The next pass comes between the file being opened and its changes being put back.
    let passing = Arc::downgrade(&r.hot_exit);
    r.documents.on_opened(move |_, _| {
        if let Some(hot_exit) = passing.upgrade() {
            hot_exit.flush();
        }
    });
    let again = r.documents.open("w1", &file).expect("open");
    assert_eq!(again.text, "// draft\nclass Main {}\n");

    // It is an ordinary document from then on: saved, its backup goes.
    r.documents.save(again.id).expect("save");
    r.hot_exit.flush();
    let session = r.hot_exit.session(&project_path).expect("session");
    assert!(session.unsaved.is_empty());
}
