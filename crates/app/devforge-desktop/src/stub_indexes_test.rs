use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use devforge_base::{Error, FileId, PluginId};
use devforge_index::{IndexInput, offsets};
use serde_json::{Value, json};

use super::{CallerCell, stub_index_defs};
use crate::declared_indexes::{DeclaredIndexes, index_def};
use crate::documents::Documents;
use crate::indexing::{Indexing, State};
use crate::sessions::{Windows, lock};
use crate::structure::Caller;
use crate::tasks::Tasks;
use crate::testing::FakeShell;

fn plugin(id: &str) -> PluginId {
    PluginId::parse(id).expect("valid id")
}

fn java() -> Value {
    json!({
        "id": "java",
        "impl": "stubs",
        "version": 1,
        "files": ["*.java"],
        "indexes": ["java.classes", "java.members"],
    })
}

/// A caller answering as a plugin that finds each `class X` of a file, counting its calls.
fn finder(calls: Arc<AtomicUsize>) -> Box<Caller> {
    Box::new(move |_plugin, implementation, method, args| {
        assert_eq!((implementation, method), ("stubs", "index"));
        calls.fetch_add(1, Ordering::SeqCst);
        let text = args["text"].as_str().unwrap_or_default();
        let mut classes = serde_json::Map::new();
        let mut at = 0;
        while let Some(found) = text[at..].find("class ") {
            let start = at + found + 6;
            let end = text[start..]
                .find(|c: char| !c.is_alphanumeric())
                .map_or(text.len(), |e| start + e);
            classes.insert(text[start..end].to_string(), json!([start]));
            at = end;
        }
        Ok(json!({ "java.classes": classes, "java.members": { "run": [0, 3] } }))
    })
}

fn cell(caller: Box<Caller>) -> CallerCell {
    let cell = CallerCell::default();
    let _ = cell.set(caller);
    cell
}

#[test]
fn every_index_named_comes_from_one_call_per_file() {
    let calls = Arc::new(AtomicUsize::new(0));
    let defs = stub_index_defs(
        &plugin("org.example.java"),
        &java(),
        cell(finder(Arc::clone(&calls))),
    )
    .expect("valid");
    let ids: Vec<&str> = defs.iter().map(|d| d.indexer.id()).collect();
    assert_eq!(ids, ["java.classes", "java.members"]);
    let (classes, members) = (&defs[0].indexer, &defs[1].indexer);
    assert!(classes.accepts(Path::new("src/A.java")));
    assert!(!classes.accepts(Path::new("src/A.kt")));
    assert!(classes.reads_path());
    assert_eq!(classes.version(), members.version());

    let text = b"class A {} class B {}";
    let input = IndexInput {
        file: FileId::new(1),
        path: Path::new("src/A.java"),
        content: text,
    };
    let found = classes.index(&input);
    let keys: Vec<&[u8]> = found.keys().map(Vec::as_slice).collect();
    assert_eq!(keys, [b"A".as_slice(), b"B"]);
    assert_eq!(offsets(&found[b"B".as_slice()]), [17]);
    let found = members.index(&input);
    assert_eq!(offsets(&found[b"run".as_slice()]), [0, 3]);
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "both indexes from one call"
    );

    let other = IndexInput {
        file: FileId::new(1),
        path: Path::new("src/B.java"),
        content: text,
    };
    classes.index(&other);
    assert_eq!(
        calls.load(Ordering::SeqCst),
        2,
        "another path is another file"
    );
}

#[test]
fn a_call_that_fails_gives_no_keys() {
    let failing: Box<Caller> = Box::new(|_, _, _, _| Err(Error::new("plugin.not-running")));
    let malformed: Box<Caller> = Box::new(|_, _, _, _| Ok(json!({ "java.classes": [1, 2] })));
    let input = IndexInput {
        file: FileId::new(1),
        path: Path::new("A.java"),
        content: b"class A {}",
    };
    for caller in [cell(failing), cell(malformed), CallerCell::default()] {
        let defs = stub_index_defs(&plugin("org.example.java"), &java(), caller).expect("valid");
        assert!(defs[0].indexer.index(&input).is_empty());
    }
}

#[test]
fn invalid_contributions_are_refused() {
    let owner = plugin("org.example.java");
    let with = |change: &dyn Fn(&mut Value)| {
        let mut payload = java();
        change(&mut payload);
        payload
    };
    let refused = [
        with(&|p| p["indexes"] = json!([])),
        with(&|p| p["indexes"] = json!(["classes"])),
        with(&|p| p["indexes"] = json!(["Java.Classes"])),
        with(&|p| p["files"] = json!([])),
        with(&|p| p["impl"] = json!(" ")),
        with(&|p| {
            p.as_object_mut().map(|o| o.remove("version"));
        }),
        with(&|p| p["key"] = json!({ "regex": "a" })),
    ];
    for payload in refused {
        let error = stub_index_defs(&owner, &payload, CallerCell::default()).expect_err("refused");
        assert_eq!(error.code(), "plugin.contribution.invalid", "{payload}");
    }
}

#[test]
fn an_id_another_plugin_holds_refuses_the_whole_contribution() {
    let indexes = DeclaredIndexes::default();
    let declared = json!({
        "id": "java.members",
        "version": 1,
        "files": ["*.java"],
        "key": { "regex": "void (\\w+)", "group": 1 },
    });
    indexes
        .add(index_def(&plugin("org.example.other"), &declared).expect("valid"))
        .expect("adds");
    let error = indexes
        .add_stub(&plugin("org.example.java"), &java())
        .expect_err("taken");
    assert_eq!(error.code(), "index.id-taken");
    assert_eq!(
        indexes.indexers().len(),
        1,
        "java.classes was not added either"
    );
    indexes.remove_plugin(&plugin("org.example.other"));
    indexes
        .add_stub(&plugin("org.example.java"), &java())
        .expect("adds");
    assert_eq!(indexes.indexers().len(), 2);
}

#[test]
fn a_plugin_reads_the_indexes_its_code_computed() {
    let project = tempfile::tempdir().expect("temp");
    let store = tempfile::tempdir().expect("temp");
    std::fs::write(
        project.path().join("Main.java"),
        "class Main { class Inner {} }",
    )
    .expect("write");
    std::fs::write(project.path().join("notes.txt"), "class Notes").expect("write");
    let shell = Arc::new(FakeShell::default());
    lock(&shell.projects).insert("main".into(), project.path().to_path_buf());
    let indexing = Indexing::new(
        shell,
        Arc::new(Tasks::new()),
        Arc::new(Windows::default()),
        Arc::new(Documents::new().expect("documents")),
    );
    indexing.set_root(store.path().to_path_buf());
    let indexes = Arc::new(DeclaredIndexes::default());
    let calls = Arc::new(AtomicUsize::new(0));
    let paths = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&paths);
    let find = finder(Arc::clone(&calls));
    indexes.set_caller(move |plugin, implementation, method, args| {
        lock(&seen).push(args["path"].as_str().unwrap_or_default().to_string());
        find(plugin, implementation, method, args)
    });
    let owner = plugin("org.example.java");
    indexes.add_stub(&owner, &java()).expect("adds");
    indexing.set_declared(&indexes.indexers());
    let root = project.path().display().to_string();
    // A window asks first: the project starts indexing.
    let _ = indexes.plugin_request(
        &indexing,
        &owner,
        "index/get",
        json!({ "root": root, "index": "java.classes", "key": "Main" }),
    );
    wait_ready(&indexing);
    let found = indexes
        .plugin_request(
            &indexing,
            &owner,
            "index/get",
            json!({ "root": root, "index": "java.classes", "key": "Inner" }),
        )
        .expect("answers");
    assert_eq!(found["dumb"], json!(false));
    let files = found["files"].as_array().expect("files");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0]["offsets"], json!([19]));
    let keys = indexes
        .plugin_request(
            &indexing,
            &owner,
            "index/keys",
            json!({ "root": root, "index": "java.classes", "prefix": "" }),
        )
        .expect("answers");
    assert_eq!(keys["keys"], json!(["Inner", "Main"]));
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "notes.txt is not asked about"
    );
    assert!(lock(&paths)[0].ends_with("Main.java"));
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
