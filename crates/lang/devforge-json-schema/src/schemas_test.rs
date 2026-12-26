use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::json;

use super::{CATALOG_URL, Loader, Remote, Settings, Status, file_url, read_schema};

/// A network of canned answers; jobs run at once.
#[derive(Default)]
pub(crate) struct FakeRemote {
    pub answers: Mutex<HashMap<String, String>>,
    pub fetched: Mutex<Vec<String>>,
    pub changes: AtomicUsize,
}

impl Remote for FakeRemote {
    fn fetch(&self, url: &str) -> Result<String, String> {
        self.fetched.lock().expect("lock").push(url.to_string());
        self.answers
            .lock()
            .expect("lock")
            .get(url)
            .cloned()
            .ok_or_else(|| "not found".to_string())
    }

    fn changed(&self) {
        self.changes.fetch_add(1, Ordering::SeqCst);
    }

    fn spawn(&self, job: Box<dyn FnOnce() + Send>) {
        job();
    }
}

pub(crate) fn remote(answers: &[(&str, serde_json::Value)]) -> Arc<FakeRemote> {
    let remote = FakeRemote::default();
    for (url, value) in answers {
        remote
            .answers
            .lock()
            .expect("lock")
            .insert((*url).to_string(), value.to_string());
    }
    Arc::new(remote)
}

#[test]
fn the_declared_schema_wins_and_meta_schemas_are_skipped() {
    let loader = Arc::new(Loader::new(remote(&[]), None));
    let settings = Settings {
        mappings: vec![(vec!["*.json".into()], "https://m.example/s.json".into())],
        download: false,
    };
    assert_eq!(
        loader
            .choose("/p/a.json", Some("./s/x.json"), &settings)
            .as_deref(),
        Some("file:///p/s/x.json")
    );
    assert_eq!(
        loader.choose(
            "/p/a.json",
            Some("http://json-schema.org/draft-07/schema#"),
            &settings
        ),
        None
    );
    assert_eq!(
        loader.choose("/p/a.json", None, &settings).as_deref(),
        Some("https://m.example/s.json")
    );
    assert_eq!(loader.choose("/p/a.yaml", None, &settings), None);
}

#[test]
fn the_catalog_maps_files_once_it_is_loaded() {
    let catalog = json!({"schemas": [
        {"name": "package", "fileMatch": ["package.json"], "url": "https://json.schemastore.org/package.json"},
        {"name": "none", "url": "https://x.example/none.json"},
    ]});
    let remote = remote(&[(CATALOG_URL, catalog)]);
    let loader = Arc::new(Loader::new(remote.clone(), None));
    let settings = Settings::default();
    assert_eq!(
        loader.choose("/p/package.json", None, &settings).as_deref(),
        Some("https://json.schemastore.org/package.json")
    );
    assert_eq!(loader.choose("/p/other.json", None, &settings), None);
    assert_eq!(*remote.fetched.lock().expect("lock"), [CATALOG_URL]);
    assert_eq!(remote.changes.load(std::sync::atomic::Ordering::SeqCst), 1);
    // Downloading off: no catalog.
    let off = Arc::new(Loader::new(self::remote(&[]), None));
    assert_eq!(
        off.choose(
            "/p/package.json",
            None,
            &Settings {
                mappings: vec![],
                download: false
            }
        ),
        None
    );
}

#[test]
fn remote_schemas_are_fetched_kept_and_not_asked_for_again_when_missing() {
    let cache = tempfile::tempdir().expect("temp");
    let remote = remote(&[("https://s.example/a.json", json!({"type": "object"}))]);
    let loader = Arc::new(Loader::new(
        remote.clone(),
        Some(cache.path().to_path_buf()),
    ));
    assert_eq!(
        loader.ensure("https://s.example/a.json#/x", true),
        Status::Ready
    );
    assert!(loader.state().set.knows("https://s.example/a.json"));
    assert_eq!(
        loader.ensure("https://s.example/gone.json", true),
        Status::Unavailable
    );
    assert_eq!(
        loader.ensure("https://s.example/gone.json", true),
        Status::Unavailable
    );
    assert_eq!(remote.fetched.lock().expect("lock").len(), 2);
    // A new run finds the kept copy without the network.
    let again = Arc::new(Loader::new(
        self::remote(&[]),
        Some(cache.path().to_path_buf()),
    ));
    assert_eq!(
        again.ensure("https://s.example/a.json", false),
        Status::Ready
    );
    // Without the network and without a copy there is nothing.
    assert_eq!(
        again.ensure("https://s.example/b.json", false),
        Status::Unavailable
    );
}

#[test]
fn local_schemas_are_read_at_once() {
    let dir = tempfile::tempdir().expect("temp");
    let file = dir.path().join("s.json");
    std::fs::write(&file, "// note\n{\"type\": \"array\",}").expect("write");
    let loader = Arc::new(Loader::new(remote(&[]), None));
    let url = file_url(&file.display().to_string());
    assert_eq!(loader.ensure(&url, false), Status::Ready);
    assert_eq!(
        loader.ensure(&file_url("/no/such/file.json"), false),
        Status::Unavailable
    );
}

#[test]
fn schemas_with_comments_and_trailing_commas_are_read() {
    assert_eq!(
        read_schema("{\"a\": [1, 2,], /* c */ \"b\": 1,}"),
        Some(json!({"a": [1, 2], "b": 1}))
    );
    assert_eq!(
        read_schema("{\"a\": \"x // \\\", ]\", // , }\n }"),
        Some(json!({"a": "x // \", ]"}))
    );
    assert_eq!(read_schema("{"), None);
}

#[test]
fn settings_are_read_from_their_values() {
    let values = json!({
        "json.schemas": [{"fileMatch": ["a.json"], "url": "/s/a.json"}, {"fileMatch": "b.json", "url": "x"}, {"url": "y"}],
        "json.schemaDownload": false,
    });
    let settings = Settings::from_values(values.as_object().expect("object"), "json");
    assert_eq!(
        settings,
        Settings {
            mappings: vec![
                (vec!["a.json".into()], "/s/a.json".into()),
                (vec!["b.json".into()], "x".into())
            ],
            download: false,
        }
    );
}
