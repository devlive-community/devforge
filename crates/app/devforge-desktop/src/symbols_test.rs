use std::sync::Arc;
use std::time::{Duration, Instant};

use devforge_base::PluginId;
use serde_json::{Value, json};

use super::{SymbolKind, SymbolSources, line_column, symbol_source};
use crate::declared_indexes::{DeclaredIndexes, index_def};
use crate::documents::Documents;
use crate::i18n::{PLATFORM, Translations};
use crate::indexing::{Indexing, State};
use crate::menus::Menus;
use crate::search::{Category, Search};
use crate::sessions::{Windows, lock};
use crate::settings::SettingsService;
use crate::tasks::Tasks;
use crate::testing::{FakeShell, projects};

fn plugin() -> PluginId {
    PluginId::parse("org.example.demo").expect("valid id")
}

#[test]
fn a_source_names_a_plugin_index_and_a_kind() {
    let source = symbol_source(
        &plugin(),
        &json!({ "index": "demo.classes", "kind": "class" }),
    )
    .expect("valid");
    assert_eq!(source.index, "demo.classes");
    assert_eq!(source.kind, SymbolKind::Class);
    for payload in [
        json!({ "index": "classes", "kind": "class" }),
        json!({ "index": "demo.classes", "kind": "type" }),
        json!({ "index": "demo.classes" }),
        json!({ "index": "demo.classes", "kind": "class", "other": 1 }),
    ] {
        let error = symbol_source(&plugin(), &payload).expect_err("refused");
        assert_eq!(error.code(), "plugin.contribution.invalid", "{payload}");
    }
    let sources = SymbolSources::default();
    let valid = json!({ "index": "demo.classes", "kind": "class" });
    sources.add(symbol_source(&plugin(), &valid).expect("valid"));
    sources.add(symbol_source(&plugin(), &valid).expect("valid"));
    assert_eq!(lock(&sources.sources).len(), 1, "added once");
    sources.remove_plugin(&plugin());
    assert!(lock(&sources.sources).is_empty());
}

#[test]
fn offsets_become_lines_and_utf16_columns() {
    let text = "a\nb😀c\r\nd";
    assert_eq!(line_column(text, 0), (0, 0));
    assert_eq!(line_column(text, 2), (1, 0));
    assert_eq!(
        line_column(text, 7),
        (1, 3),
        "the emoji is two UTF-16 units"
    );
    assert_eq!(
        line_column(text, 4),
        (1, 1),
        "inside a character: its start"
    );
    assert_eq!(line_column(text, 100), (2, 1));
}

const MAIN: &str = "package demo;\n\nclass UserController {\n    void handleUser() {}\n}\n";
const OTHER: &str = "class UserService { void save() {} }\nclass Unrelated {}\n";

fn declared(id: &str, pattern: &str) -> Value {
    json!({ "id": id, "version": 1, "files": ["*.java"], "key": { "regex": pattern, "group": 1 } })
}

#[test]
fn goto_class_and_symbol_find_names_in_plugins_indexes() {
    let project = tempfile::tempdir().expect("temp");
    let store = tempfile::tempdir().expect("temp");
    std::fs::create_dir_all(project.path().join("src/demo")).expect("dir");
    std::fs::write(project.path().join("src/demo/UserController.java"), MAIN).expect("write");
    std::fs::write(project.path().join("src/Other.java"), OTHER).expect("write");
    let shell = Arc::new(FakeShell::default());
    lock(&shell.projects).insert("main".into(), project.path().to_path_buf());
    let documents = Arc::new(Documents::new().expect("documents"));
    let indexing = Indexing::new(
        Arc::clone(&shell) as Arc<dyn crate::projects::Shell>,
        Arc::new(Tasks::new()),
        Arc::new(Windows::default()),
        Arc::clone(&documents),
    );
    indexing.set_root(store.path().to_path_buf());
    let indexes = DeclaredIndexes::default();
    for (id, pattern) in [
        ("demo.classes", "class (\\w+)"),
        ("demo.members", "void (\\w+)"),
    ] {
        indexes
            .add(index_def(&plugin(), &declared(id, pattern)).expect("valid"))
            .expect("adds");
    }
    indexing.set_declared(&indexes.indexers());
    let sources = Arc::new(SymbolSources::default());
    for (index, kind) in [("demo.classes", "class"), ("demo.members", "symbol")] {
        sources.add(
            symbol_source(&plugin(), &json!({ "index": index, "kind": kind })).expect("valid"),
        );
    }
    let translations = Arc::new(Translations::new(vec!["en-US".into()]).expect("translations"));
    let settings = Arc::new(
        SettingsService::new(&PluginId::parse(PLATFORM).expect("id"), None).expect("settings"),
    );
    let menus = Arc::new(
        Menus::new(
            Arc::clone(&translations),
            Arc::new(projects(&shell)),
            Arc::clone(&documents),
            Arc::default(),
        )
        .expect("menus"),
    );
    let search = Search::new(shell, menus, settings, translations);
    assert!(
        search
            .query("main", "user", Some(Category::Class), 10)
            .is_empty(),
        "nothing before the indexes are set"
    );
    search.set_symbols(Arc::clone(&indexing), Arc::clone(&sources));
    wait_ready(&indexing);

    let classes = search.query("main", "UserCon", Some(Category::Class), 10);
    let titles: Vec<&str> = classes.iter().map(|h| h.title.as_str()).collect();
    assert_eq!(titles, ["UserController"]);
    let hit = &classes[0];
    assert_eq!(hit.category, Category::Class);
    assert_eq!(hit.detail, "src/demo/UserController.java");
    assert_eq!(hit.data["line"], json!(2));
    assert_eq!(hit.data["from"], json!(6));
    assert_eq!(hit.data["to"], json!(20));
    assert!(
        hit.data["path"]
            .as_str()
            .expect("path")
            .ends_with("UserController.java")
    );

    let symbols = search.query("main", "user", Some(Category::Symbol), 10);
    let mut found: Vec<(&str, Category)> = symbols
        .iter()
        .map(|h| (h.title.as_str(), h.category))
        .collect();
    found.sort_by_key(|(title, _)| *title);
    assert_eq!(
        found,
        [
            ("UserController", Category::Class),
            ("UserService", Category::Class),
            ("handleUser", Category::Symbol)
        ],
        "symbols hold classes too"
    );
    assert!(
        search
            .query("main", "save", Some(Category::Class), 10)
            .is_empty(),
        "a method is not a class"
    );
    assert!(
        search
            .query("main", "", Some(Category::Symbol), 10)
            .is_empty()
    );
    let all = search.query("main", "UserCon", None, 10);
    assert_eq!(
        all.first().map(|h| h.category),
        Some(Category::Class),
        "classes lead the list of all"
    );

    sources.remove_plugin(&plugin());
    assert!(
        search
            .query("main", "UserCon", Some(Category::Class), 10)
            .is_empty()
    );
}

fn wait_ready(indexing: &Arc<Indexing>) {
    let started = Instant::now();
    loop {
        let status = indexing.status("main").expect("status").expect("a project");
        if status.state == State::Ready && !indexing.is_busy() {
            return;
        }
        assert!(started.elapsed() < Duration::from_secs(10), "{status:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}
