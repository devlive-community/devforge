use std::sync::{Arc, Mutex};

use devforge_base::{CancellationToken, Error, PluginId};
use serde_json::{Value, json};

use super::{FileProblems, Inspection, Lines, Summary};
use crate::documents::Documents;
use crate::i18n::{PLATFORM, Translations};
use crate::menus::Menus;
use crate::search::Search;
use crate::sessions::lock;
use crate::settings::SettingsService;
use crate::structure::{ProviderDef, Structures};
use crate::testing::{FakeShell, file_checkers, projects};

fn def(name: &str, extension: &str) -> ProviderDef {
    ProviderDef {
        plugin: PluginId::parse(&format!("com.example.{name}")).expect("id"),
        language: name.into(),
        implementation: name.into(),
        extensions: vec![extension.into()],
        filenames: Vec::new(),
        within: None,
    }
}

/// Inspects a project of `files`: `.a` files have a problem where they say `bad`, checkers
/// find line 1 of `.b` files wrong, and `.c` files cannot be read by their plugin.
fn inspect(files: &[(&str, &str)]) -> (Summary, Vec<FileProblems>, Vec<Value>) {
    let project = tempfile::tempdir().expect("project");
    for (name, text) in files {
        let path = project.path().join(name);
        std::fs::create_dir_all(path.parent().expect("folder")).expect("folder");
        std::fs::write(path, text).expect("file");
    }
    let shell = Arc::new(FakeShell::default());
    lock(&shell.projects).insert("main".into(), project.path().to_path_buf());
    let translations = Arc::new(Translations::new(vec!["en-US".into()]).expect("translations"));
    let settings = Arc::new(
        SettingsService::new(&PluginId::parse(PLATFORM).expect("id"), None).expect("settings"),
    );
    let documents = Arc::new(Documents::new().expect("documents"));
    let menus = Arc::new(
        Menus::new(
            Arc::clone(&translations),
            Arc::new(projects(&shell)),
            Arc::clone(&documents),
            Arc::default(),
        )
        .expect("menus"),
    );
    let search = Arc::new(Search::new(shell, menus, settings, translations));
    let structures = Arc::new(Structures::new());
    structures.add(def("a", ".a"));
    structures.add(def("c", ".c"));
    let checkers = file_checkers();
    checkers.add(def("b", ".b"));
    let inspection = Inspection::new(search, documents, structures, checkers);
    let asked = Arc::new(Mutex::new(Vec::new()));
    let calls = Arc::clone(&asked);
    inspection.set_caller(move |_, implementation, _, args| {
        lock(&calls).push(args.clone());
        match implementation {
            "a" => {
                let text = args["text"].as_str().expect("text");
                let found: Vec<Value> = text
                    .match_indices("bad")
                    .map(|(at, _)| json!({"start": at, "end": at + 3, "severity": "error", "key": "bad", "params": {"n": 1}}))
                    .collect();
                Ok(json!({ "diagnostics": found }))
            }
            "b" => Ok(json!({"findings": [{"line": 1, "message": "Wrong"}]})),
            _ => Err(Error::new("plugin.crashed")),
        }
    });
    let mut found = Vec::new();
    let summary = inspection
        .run("main", &CancellationToken::new(), &mut |_, _, files| {
            found.extend(files);
        })
        .expect("inspect");
    found.sort_by(|a, b| a.relative.cmp(&b.relative));
    let asked = lock(&asked).clone();
    (summary, found, asked)
}

#[test]
fn problems_of_providers_and_checkers_are_listed_by_file() {
    let (summary, found, asked) = inspect(&[
        ("one.a", "good\n\u{e9} bad\n"),
        ("two.b", "text\n"),
        ("fine.a", "good\n"),
        ("other.txt", "bad\n"),
        ("target/out.a", "bad\n"),
    ]);
    assert_eq!((summary.files, summary.problems), (3, 2));
    assert!(summary.failed.is_empty() && !summary.limited);
    let seen: Vec<_> = found.iter().map(|f| f.relative.as_str()).collect();
    assert_eq!(seen, ["one.a", "two.b"]);
    let problem = &found[0].problems[0];
    assert_eq!((problem.line, problem.from, problem.to), (1, 2, 5));
    assert_eq!(problem.key.as_deref(), Some("bad"));
    assert_eq!(
        problem.plugin.as_ref().map(PluginId::as_str),
        Some("com.example.a")
    );
    assert_eq!(found[1].problems[0].message.as_deref(), Some("Wrong"));
    // Providers are to give everything, however long it takes to load.
    assert!(
        asked
            .iter()
            .filter(|args| args.get("text").is_some())
            .all(|args| args["problems"] == true && args["wait"] == true)
    );
}

#[test]
fn a_failing_plugin_is_named_and_not_asked_for_every_file() {
    let names: Vec<String> = (0..9).map(|n| format!("{n}.c")).collect();
    let files: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "x")).collect();
    let (summary, found, asked) = inspect(&files);
    assert_eq!((summary.files, found.len(), asked.len()), (9, 0, 5));
    let failed: Vec<_> = summary.failed.iter().map(PluginId::as_str).collect();
    assert_eq!(failed, ["com.example.c"]);
}

#[test]
fn a_place_is_kept_to_its_first_line() {
    let lines = Lines::new("ab\r\n\u{1f600}cd\nend");
    assert_eq!(lines.place(1, 9), (0, 1, 2));
    assert_eq!(lines.place(8, 9), (1, 2, 3));
    assert_eq!(lines.place(11, 14), (2, 0, 3));
    assert_eq!(lines.place(99, 100), (2, 3, 3));
}
