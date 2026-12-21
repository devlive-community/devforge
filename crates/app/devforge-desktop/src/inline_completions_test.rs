use std::path::Path;

use devforge_base::{CancellationToken, Error, PluginId};
use serde_json::json;

use super::{COMPLETE, InlineCompletions, first_chars, last_chars, provider_def};
use crate::documents::Documents;

fn plugin(id: &str) -> PluginId {
    PluginId::parse(id).expect("id")
}

/// An open document of `text` in a file named `name`.
fn open(name: &str, text: &str) -> (tempfile::TempDir, Documents, devforge_core::DocumentId) {
    let dir = tempfile::tempdir().expect("temp");
    let file = dir.path().join(name);
    std::fs::write(&file, text).expect("write");
    let documents = Documents::new().expect("documents");
    let id = documents.open("project-1", &file).expect("open").id;
    (dir, documents, id)
}

#[test]
fn providers_are_declared_and_picked_by_file_and_priority() {
    let low = provider_def(
        &plugin("com.example.low"),
        &json!({ "id": "a", "impl": "x" }),
    )
    .expect("every file");
    let high = provider_def(
        &plugin("com.example.high"),
        &json!({ "id": "b", "impl": "y", "priority": 10, "extensions": [".java"] }),
    )
    .expect("java");
    assert!(
        provider_def(
            &plugin("com.example.bad"),
            &json!({ "id": "c", "impl": "z", "rank": 1 })
        )
        .is_err(),
        "unknown fields are refused"
    );
    let completions = InlineCompletions::default();
    completions.add(low);
    completions.add(high);
    let order = |path: &str| -> Vec<String> {
        completions
            .providers_for(Path::new(path))
            .into_iter()
            .map(|d| d.plugin.as_str().to_string())
            .collect()
    };
    assert_eq!(order("/p/A.JAVA"), ["com.example.high", "com.example.low"]);
    assert_eq!(order("/p/a.rs"), ["com.example.low"]);
    completions.remove_plugin(&plugin("com.example.low"));
    assert!(order("/p/a.rs").is_empty());
}

#[test]
fn the_first_provider_with_a_suggestion_answers_and_a_failing_one_is_passed_over() {
    let (_dir, documents, id) = open("A.java", "class A {\n  int x = \n}\n");
    let completions = InlineCompletions::default();
    for (name, priority) in [
        ("com.example.broken", 30),
        ("com.example.quiet", 20),
        ("com.example.fim", 10),
        ("com.example.never", 0),
    ] {
        completions.add(
            provider_def(
                &plugin(name),
                &json!({ "id": "i", "impl": "inline", "priority": priority }),
            )
            .expect("def"),
        );
    }
    completions.set_caller(|plugin, implementation, method, args, _timeout| {
        assert_eq!((implementation, method), ("inline", COMPLETE));
        assert_eq!(args["prefix"], "class A {\n  int x = ");
        assert_eq!(args["suffix"], "\n}\n");
        match plugin.as_str() {
            "com.example.broken" => Err(Error::new("boom")),
            "com.example.quiet" => Ok(json!({ "items": [{ "text": "" }] })),
            "com.example.fim" => Ok(json!({ "items": [{ "text": "42;" }] })),
            other => panic!("{other} is not asked once one answered"),
        }
    });
    let token = CancellationToken::new();
    let found = completions
        .complete(&documents, id, 0, 20, None, &token)
        .expect("complete")
        .expect("a suggestion");
    assert_eq!(
        (found.text.as_str(), found.plugin.as_str()),
        ("42;", "com.example.fim")
    );
    // Another version, or a cancelled request, gets nothing.
    assert_eq!(
        completions
            .complete(&documents, id, 7, 20, None, &token)
            .expect("stale"),
        None
    );
    token.cancel();
    assert_eq!(
        completions
            .complete(&documents, id, 0, 20, None, &token)
            .expect("cancelled"),
        None
    );
}

#[test]
fn the_window_around_the_cursor_is_cut_by_characters() {
    assert_eq!(last_chars("héllo", 3), "llo");
    assert_eq!(last_chars("hé", 5), "hé");
    assert_eq!(last_chars("abc", 0), "");
    assert_eq!(first_chars("héllo", 2), "hé");
    assert_eq!(first_chars("ab", 5), "ab");
}

#[test]
fn a_final_answer_keeps_the_other_providers_from_asking() {
    let (_dir, documents, id) = open("A.java", "class A {\n  int x = \n}\n");
    let completions = InlineCompletions::default();
    for (name, priority) in [("com.example.final", 40), ("com.example.after", 0)] {
        completions.add(
            provider_def(
                &plugin(name),
                &json!({ "id": "i", "impl": "inline", "priority": priority }),
            )
            .expect("def"),
        );
    }
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = std::sync::Arc::clone(&asked);
    completions.set_caller(move |plugin, _implementation, _method, _args, _timeout| {
        seen.lock()
            .expect("asked")
            .push(plugin.as_str().to_string());
        Ok(json!({ "items": [], "final": true }))
    });
    let found = completions
        .complete(&documents, id, 0, 20, None, &CancellationToken::new())
        .expect("complete");
    assert_eq!(found, None);
    assert_eq!(*asked.lock().expect("asked"), ["com.example.final"]);
}

#[test]
fn an_edit_elsewhere_comes_with_its_range_when_it_fits_the_text() {
    let (_dir, documents, id) = open("A.java", "int a = 1;\nint b = a;\n");
    let completions = InlineCompletions::default();
    for (name, priority) in [("com.example.far", 20), ("com.example.next", 10)] {
        completions.add(
            provider_def(
                &plugin(name),
                &json!({ "id": "i", "impl": "inline", "priority": priority }),
            )
            .expect("def"),
        );
    }
    completions.set_caller(|plugin, _implementation, _method, _args, _timeout| {
        Ok(match plugin.as_str() {
            // Past the end of the text: passed over.
            "com.example.far" => {
                json!({ "items": [{ "text": "x", "range": { "start": 4, "end": 99 } }] })
            }
            _ => json!({ "items": [{ "text": "c", "range": { "start": 19, "end": 20 } }] }),
        })
    });
    let found = completions
        .complete(&documents, id, 0, 5, None, &CancellationToken::new())
        .expect("complete")
        .expect("an edit");
    assert_eq!(found.plugin.as_str(), "com.example.next");
    assert_eq!(found.range, Some(super::Span { start: 19, end: 20 }));
    assert_eq!(
        serde_json::to_value(&found).expect("json")["range"],
        json!({ "start": 19, "end": 20 })
    );
}
