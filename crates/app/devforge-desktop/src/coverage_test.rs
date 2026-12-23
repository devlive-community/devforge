use std::sync::Arc;
use std::time::{Duration, SystemTime};

use devforge_base::{Error, PluginId};
use serde_json::{Value, json};

use super::{Coverage, FileLines, measurer};
use crate::run_history::RunHistory;
use crate::sessions::Windows;
use crate::testing::FakeShell;

#[test]
fn a_window_keeps_its_latest_report_until_it_is_cleared() {
    let dir = tempfile::tempdir().expect("temp");
    let path = dir.path().join("A.java");
    std::fs::write(&path, "class A {}\n").expect("write");
    let coverage = Coverage::new(Arc::new(Windows::default()), Arc::new(FakeShell::default()));
    let file = FileLines {
        path: path.clone(),
        covered: vec![1, 2],
        partly: vec![3],
        missed: vec![],
    };
    let later = SystemTime::now() + Duration::from_secs(60);
    coverage.take("w", 7, "Main", later, Ok(vec![file.clone()]));
    let summary = coverage.summary("w");
    assert_eq!(summary["execution"], 7);
    assert_eq!(
        summary["files"],
        json!([{ "path": path, "covered": 2, "partly": 1, "missed": 0 }])
    );
    assert_eq!(coverage.lines("w", &path), Some(file.clone()));
    assert_eq!(coverage.lines("w", &dir.path().join("B.java")), None);
    assert_eq!(coverage.summary("other"), Value::Null);

    coverage.take("w", 8, "Main", later, Err(Error::new("sample.failed")));
    assert_eq!(coverage.summary("w")["execution"], 7, "the last one stays");

    let before = SystemTime::now() - Duration::from_secs(60);
    coverage.take("w", 9, "Main", before, Ok(vec![file]));
    assert_eq!(coverage.lines("w", &path), None, "written since it ran");

    assert!(coverage.clear("w"));
    assert_eq!(coverage.summary("w"), Value::Null);
}

#[test]
fn a_measurer_names_the_types_it_measures() {
    let plugin = PluginId::parse("com.example.sample").expect("id");
    let payload = json!({ "id": "a", "impl": "x", "types": ["com.example.sample/app"] });
    let found = measurer(&plugin, &payload).expect("valid");
    assert_eq!(found.types, ["com.example.sample/app"]);
    assert!(measurer(&plugin, &json!({ "id": "a", "impl": "x" })).is_err());
}

#[test]
fn a_reopened_project_has_its_latest_report() {
    let store = Arc::new(devforge_store::Store::in_memory().expect("store"));
    let history = Arc::new(RunHistory::new(store).expect("history"));
    let open = || {
        let shell = FakeShell::default();
        let mut projects = shell.projects.lock().expect("projects");
        projects.insert("w".into(), "/p".into());
        drop(projects);
        let coverage = Coverage::new(Arc::new(Windows::default()), Arc::new(shell));
        coverage.set_history(Arc::clone(&history));
        coverage
    };
    let file = FileLines {
        path: "/p/A.java".into(),
        covered: vec![1],
        partly: vec![],
        missed: vec![],
    };
    let first = open();
    first.take("w", 7, "Main", SystemTime::now(), Ok(vec![file]));
    assert_eq!(first.summary("w")["execution"], 7);
    first.window_closed("w");

    let second = open();
    let summary = second.summary("w");
    assert_eq!(
        (&summary["execution"], &summary["name"]),
        (&Value::Null, &json!("Main"))
    );
    assert_eq!(summary["files"][0]["covered"], 1);
    assert_eq!(second.summary("other"), Value::Null);
    assert!(second.clear("w"));
    assert_eq!(open().summary("w"), Value::Null);
}
