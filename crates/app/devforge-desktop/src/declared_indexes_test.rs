use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use devforge_base::PluginId;
use devforge_index::FileIndexer;
use serde_json::{Value, json};

use super::{DeclaredIndexes, index_def};
use crate::documents::Documents;
use crate::indexing::{Indexing, State};
use crate::sessions::{Windows, lock};
use crate::tasks::Tasks;
use crate::testing::FakeShell;

fn plugin(id: &str) -> PluginId {
    PluginId::parse(id).expect("valid id")
}

fn gav() -> Value {
    json!({
        "id": "maven.gav",
        "version": 1,
        "files": ["pom.xml"],
        "key": { "xpath": "/project/(groupId|parent/groupId)" },
    })
}

#[test]
fn an_index_is_read_from_its_contribution() {
    let owner = plugin("org.example.maven");
    let def = index_def(&owner, &gav()).expect("valid");
    assert_eq!(def.indexer.id(), "maven.gav");
    assert!(def.indexer.accepts(std::path::Path::new("a/pom.xml")));
    let many = json!({
        "id": "spring.keys",
        "version": 1,
        "files": ["application*.yml", "application*.properties"],
        "keys": [
            { "keyPaths": true },
            { "regex": "@Value\\(\"\\$\\{(?<key>[^}:]+)", "group": "key" },
            { "regex": "(a)(b)", "group": 2 },
            { "jsonpath": "$.spring.*~" },
        ],
    });
    index_def(&owner, &many).expect("valid");

    let same = index_def(&owner, &gav()).expect("valid");
    let mut changed = gav();
    changed["files"] = json!(["pom.xml", "*.pom"]);
    let changed = index_def(&owner, &changed).expect("valid");
    assert_eq!(def.indexer.version(), same.indexer.version());
    assert_ne!(
        def.indexer.version(),
        changed.indexer.version(),
        "a changed declaration starts the index over"
    );
}

#[test]
fn invalid_indexes_are_refused() {
    let owner = plugin("org.example.maven");
    let with = |change: &dyn Fn(&mut Value)| {
        let mut payload = gav();
        change(&mut payload);
        payload
    };
    let refused = [
        with(&|p| p["id"] = json!("gav")),
        with(&|p| p["id"] = json!("Maven.Gav")),
        with(&|p| p["id"] = json!(".gav")),
        with(&|p| p["files"] = json!([])),
        with(&|p| {
            p.as_object_mut().map(|o| o.remove("key"));
        }),
        with(&|p| p["key"] = json!({ "xpath": "/a", "regex": "a" })),
        with(&|p| p["key"] = json!({ "xpath": "/a", "group": 1 })),
        with(&|p| p["key"] = json!({ "xpath": "a" })),
        with(&|p| p["key"] = json!({ "regex": "(" })),
        with(&|p| p["key"] = json!({ "regex": "(a)", "group": 3 })),
        with(&|p| p["key"] = json!({ "keyPaths": false })),
        with(&|p| p["key"] = json!({ "jsonpath": "a.b" })),
        with(&|p| p["other"] = json!(1)),
    ];
    for payload in refused {
        let error = index_def(&owner, &payload).expect_err("refused");
        assert_eq!(error.code(), "plugin.contribution.invalid", "{payload}");
    }
}

#[test]
fn an_id_belongs_to_one_plugin() {
    let indexes = DeclaredIndexes::default();
    let heard = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&heard);
    indexes.on_change(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    let first = plugin("org.example.maven");
    indexes
        .add(index_def(&first, &gav()).expect("valid"))
        .expect("adds");
    let error = indexes
        .add(index_def(&plugin("org.example.other"), &gav()).expect("valid"))
        .expect_err("taken");
    assert_eq!(error.code(), "index.id-taken");
    indexes
        .add(index_def(&first, &gav()).expect("valid"))
        .expect("the same plugin again");
    assert_eq!(indexes.indexers().len(), 1);
    assert_eq!(heard.load(Ordering::SeqCst), 2);
    indexes.remove_plugin(&first);
    assert!(indexes.indexers().is_empty());
    assert_eq!(heard.load(Ordering::SeqCst), 3);
}

const POM: &str = "<project><parent><groupId>org.parent</groupId></parent>\
                   <groupId>org.example</groupId></project>";

#[test]
fn plugins_read_the_indexes_they_declared_while_they_are_declared() {
    let project = tempfile::tempdir().expect("temp");
    let store = tempfile::tempdir().expect("temp");
    std::fs::create_dir(project.path().join("app")).expect("dir");
    std::fs::write(project.path().join("app").join("pom.xml"), POM).expect("write");
    std::fs::write(project.path().join("notes.txt"), "org.example").expect("write");
    let shell = Arc::new(FakeShell::default());
    lock(&shell.projects).insert("main".into(), project.path().to_path_buf());
    let indexing = Indexing::new(
        shell,
        Arc::new(Tasks::new()),
        Arc::new(Windows::default()),
        Arc::new(Documents::new().expect("documents")),
    );
    indexing.set_root(store.path().to_path_buf());
    let declared = Arc::new(DeclaredIndexes::default());
    let owner = plugin("org.example.maven");
    declared
        .add(index_def(&owner, &gav()).expect("valid"))
        .expect("adds");
    indexing.set_declared(&declared.indexers());
    let root = project.path().display().to_string();
    let ask = |who: &PluginId, method: &str, params: Value| {
        declared.plugin_request(&indexing, who, method, params)
    };
    let early = ask(
        &owner,
        "index/get",
        json!({ "root": root, "index": "maven.gav", "key": "org.example" }),
    )
    .expect("answers");
    assert_eq!(
        early,
        json!({ "dumb": true, "files": [] }),
        "no window showed it yet"
    );

    wait_ready(&indexing);
    let found = ask(
        &owner,
        "index/get",
        json!({ "root": root, "index": "maven.gav", "key": "org.example" }),
    )
    .expect("answers");
    assert_eq!(found["dumb"], json!(false));
    let files = found["files"].as_array().expect("files");
    assert_eq!(files.len(), 1, "notes.txt is not a pom");
    let path = files[0]["path"].as_str().expect("path");
    assert!(path.ends_with("pom.xml"), "{path}");
    let offset = files[0]["offsets"][0].as_u64().expect("offset") as usize;
    assert_eq!(&POM[offset..offset + 11], "org.example");
    let keys = ask(
        &owner,
        "index/keys",
        json!({ "root": root, "index": "maven.gav", "prefix": "org.", "limit": 1 }),
    )
    .expect("answers");
    assert_eq!(keys, json!({ "dumb": false, "keys": ["org.example"] }));

    let error = ask(
        &plugin("org.example.other"),
        "index/get",
        json!({ "root": root, "index": "maven.gav", "key": "x" }),
    )
    .expect_err("not its index");
    assert_eq!(error.code(), "index.not-declared");

    declared.remove_plugin(&owner);
    indexing.set_declared(&declared.indexers());
    let gone = indexing
        .read(project.path(), |index| index.indexes().has("maven.gav"))
        .expect("open");
    assert!(!gone, "the index went away with its plugin");
    let error = ask(
        &owner,
        "index/get",
        json!({ "root": root, "index": "maven.gav", "key": "x" }),
    )
    .expect_err("no longer declared");
    assert_eq!(error.code(), "index.not-declared");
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
