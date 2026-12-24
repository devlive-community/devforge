use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use devforge_base::PluginId;
use serde_json::json;

use super::{FileCheckers, checker_def, line_ranges, place};
use crate::decorations::{Decorations, Severity};
use crate::documents::Documents;
use crate::i18n::Translations;

fn until(what: &str, done: impl Fn() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(10), "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_file_is_checked_when_opened_and_saved() {
    let dir = tempfile::tempdir().expect("temp");
    let file = dir.path().join("a.sample");
    std::fs::write(&file, "one bad\n").expect("write");
    let documents = Arc::new(Documents::new().expect("documents"));
    let decorations = Arc::new(Decorations::new());
    let translations = Arc::new(Translations::new(Vec::new()).expect("translations"));
    let checkers = FileCheckers::new(
        Arc::clone(&documents),
        Arc::clone(&decorations),
        translations,
    );
    let plugin = PluginId::parse("com.example.sample").expect("id");
    let payload = json!({ "id": "style", "impl": "checker", "extensions": [".sample"] });
    checkers.add(checker_def(&plugin, &payload).expect("def"));
    checkers.set_caller(|_, implementation, method, args| {
        assert_eq!((implementation, method), ("checker", "check"));
        assert_eq!(args["project"], json!("/project"));
        let path = PathBuf::from(args["path"].as_str().expect("path"));
        let text = std::fs::read_to_string(path).expect("read");
        Ok(match text.find("bad") {
            Some(at) => json!({ "findings": [
                { "line": 1, "column": at + 1, "message": "no good", "code": "Bad" },
                { "line": 1, "key": "no {what}", "params": { "what": "luck" } },
            ] }),
            None => json!(null),
        })
    });
    checkers.follow(|window| (window == "main").then(|| PathBuf::from("/project")));

    let other = documents.open("welcome", &file).expect("open").id;
    assert!(decorations.get(other).is_empty(), "no project, no check");
    let id = documents.open("main", &file).expect("open").id;
    until("it is checked", || !decorations.get(id).is_empty());
    let shown = decorations.get(id);
    let found = &shown[0].diagnostics[0];
    assert_eq!((found.from, found.to), (4, 7));
    assert_eq!(found.severity, Severity::Warning);
    assert_eq!(found.source.as_deref(), Some("style"));
    assert_eq!(shown[0].diagnostics[1].message, "no luck");

    let version = documents.get(id).expect("doc").version;
    documents
        .replace_text(id, version, "one good\n")
        .expect("edit");
    documents.save(id).expect("save");
    until("it is checked again", || decorations.get(id).is_empty());

    // Its plugin learned something: the file is checked although nobody saved it.
    std::fs::write(&file, "now bad\n").expect("write");
    checkers.check_again(&PluginId::parse("com.example.other").expect("id"));
    checkers.check_again(&plugin);
    until("it is checked anew", || !decorations.get(id).is_empty());

    checkers.remove_plugin(&plugin);
    assert!(checkers.checkers_of(Path::new("/a.sample")).is_empty());
}

#[test]
fn a_finding_marks_a_word_or_its_line() {
    let text = "  int héllo = 1;\r\n\n";
    let lines = line_ranges(text);
    let marked = |line, column| {
        let range = place(text, &lines, line, column, None);
        &text[range.start().to_usize()..range.end().to_usize()]
    };
    assert_eq!(marked(1, Some(7)), "héllo");
    assert_eq!(marked(1, Some(13)), "=");
    assert_eq!(marked(1, None), "int héllo = 1;");
    assert_eq!(marked(1, Some(1)), "int héllo = 1;");
    assert_eq!(marked(1, Some(99)), "int héllo = 1;");
    assert_eq!(marked(2, Some(3)), "");
    assert_eq!(marked(99, None), "", "past the end");
    let part = place(text, &lines, 1, Some(7), Some(2));
    assert_eq!(part.len().to_usize(), "hé".len());
    let first = place(text, &lines, 1, Some(3), Some(3));
    assert_eq!(
        first.len().to_usize(),
        "int".len(),
        "the first word, not the line"
    );
}

#[test]
fn a_file_opened_twice_at_once_shows_what_every_checker_finds() {
    let dir = tempfile::tempdir().expect("temp");
    let file = dir.path().join("a.sample");
    std::fs::write(&file, "bad\n").expect("write");
    let documents = Arc::new(Documents::new().expect("documents"));
    let decorations = Arc::new(Decorations::new());
    let translations = Arc::new(Translations::new(Vec::new()).expect("translations"));
    let checkers = FileCheckers::new(
        Arc::clone(&documents),
        Arc::clone(&decorations),
        translations,
    );
    let plugin = PluginId::parse("com.example.sample").expect("id");
    for id in ["one", "two"] {
        let payload = json!({ "id": id, "impl": id, "extensions": [".sample"] });
        checkers.add(checker_def(&plugin, &payload).expect("def"));
    }
    checkers.set_caller(|_, _, _, _| {
        std::thread::sleep(Duration::from_millis(30));
        Ok(json!({ "findings": [{ "line": 1, "message": "no good" }] }))
    });
    checkers.follow(|_| Some(PathBuf::from("/project")));
    let id = documents.open("main", &file).expect("open").id;
    std::thread::sleep(Duration::from_millis(15));
    documents.open("main", &file).expect("open again");
    until("both are shown", || decorations.get(id).len() == 2);
}
