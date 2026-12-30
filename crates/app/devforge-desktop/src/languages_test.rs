use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use devforge_base::{FileId, PluginId};
use devforge_index::{FileIndexer, IdIndexer, IndexInput, place};
use devforge_plugin_manifest::Manifest;
use serde_json::json;

use super::{LANGUAGE_POINT, Languages, language_def};

fn plugin(id: &str) -> PluginId {
    PluginId::parse(id).expect("valid id")
}

#[test]
fn a_language_is_read_from_its_contribution() {
    let def = language_def(
        &plugin("org.example.java"),
        &json!({
            "id": "java",
            "extensions": [".java"],
            "lineComments": ["//"],
            "blockComments": [["/*", "*/"]],
            "strings": ["\"\"\"", "\""],
            "escape": "\\",
            "wordChars": "_$",
        }),
    )
    .expect("valid");
    assert_eq!(def.id, "java");
    let syntax = &def.language.syntax;
    assert_eq!(
        syntax.block_comments,
        [("/*".to_string(), "*/".to_string())]
    );
    assert_eq!(syntax.escape, Some(b'\\'));
    assert_eq!(syntax.word_chars, b"_$");
}

#[test]
fn invalid_languages_are_refused() {
    let owner = plugin("org.example.lang");
    let refused = [
        json!({ "id": "", "extensions": [".x"] }),
        json!({ "id": "x" }),
        json!({ "id": "x", "extensions": ["x"] }),
        json!({ "id": "x", "extensions": [".x"], "lineComments": [""] }),
        json!({ "id": "x", "extensions": [".x"], "strings": ["a b"] }),
        json!({ "id": "x", "extensions": [".x"], "escape": "ab" }),
        json!({ "id": "x", "extensions": [".x"], "wordChars": "a" }),
        json!({ "id": "x", "extensions": [".x"], "brackets": [] }),
    ];
    for payload in refused {
        let error = language_def(&owner, &payload).expect_err("refused");
        assert_eq!(error.code(), "plugin.contribution.invalid", "{payload}");
    }
}

#[test]
fn listeners_hear_changes_and_the_order_does_not_follow_the_start_order() {
    let languages = Languages::default();
    let heard = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&heard);
    languages.on_change(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    let def = |owner: &str, extension: &str| {
        language_def(
            &plugin(owner),
            &json!({ "id": "l", "extensions": [extension] }),
        )
        .expect("valid")
    };
    languages.add(def("org.example.zeta", ".z"));
    languages.add(def("org.example.alpha", ".a"));
    assert_eq!(heard.load(Ordering::SeqCst), 2);
    let order: Vec<String> = languages
        .languages()
        .into_iter()
        .map(|l| l.extensions[0].clone())
        .collect();
    assert_eq!(order, [".a", ".z"]);
    languages.remove_plugin(&plugin("org.example.other"));
    assert_eq!(
        heard.load(Ordering::SeqCst),
        2,
        "nothing removed, nothing heard"
    );
    languages.remove_plugin(&plugin("org.example.zeta"));
    assert_eq!(heard.load(Ordering::SeqCst), 3);
    assert_eq!(languages.languages().len(), 1);
}

#[test]
fn the_official_plugins_declare_valid_languages() {
    let plugins = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../plugins");
    let languages = Languages::default();
    let mut ids = Vec::new();
    for entry in std::fs::read_dir(plugins).expect("plugins").flatten() {
        let Ok(text) = std::fs::read_to_string(entry.path().join("plugin.toml")) else {
            continue;
        };
        let manifest = Manifest::parse(&text).expect("plugin manifest");
        for payload in manifest
            .extensions
            .get(LANGUAGE_POINT)
            .into_iter()
            .flatten()
        {
            let def = language_def(&manifest.plugin.id, payload).expect("valid language");
            ids.push(def.id.clone());
            languages.add(def);
        }
    }
    ids.sort();
    assert_eq!(
        ids,
        [
            "c",
            "cmake",
            "cpp",
            "csharp",
            "css",
            "dockerfile",
            "dockerignore",
            "dotenv",
            "editorconfig",
            "eslintignore",
            "gitignore",
            "go",
            "gomod",
            "graphql",
            "groovy",
            "html",
            "java",
            "javascript",
            "json",
            "justfile",
            "kotlin",
            "lua",
            "makefile",
            "markdown",
            "nginx",
            "npmignore",
            "php",
            "prettierignore",
            "properties",
            "protobuf",
            "python",
            "ruby",
            "rust",
            "scss",
            "shell",
            "sql",
            "toml",
            "typescript",
            "vue",
            "xml",
            "yaml"
        ]
    );
    // What the core has no lists of: the plugins say it.
    let folders: Vec<_> = languages.source_folders().into_iter().collect();
    assert_eq!(folders, ["groovy", "java", "kotlin", "scala"]);
    let files = languages.name_files();
    assert!(files.full.contains("properties") && files.full.contains("kt"));
    assert!(files.short.contains("kt") && !files.short.contains("java"));
    assert!(files.artifacts.contains("pom.xml") && files.folders.contains("META-INF"));
    let comment = |path: &str| languages.comment(std::path::Path::new(path), "a");
    assert_eq!(
        ["a.py", "a.lua", "a.html", "a.unknown"].map(comment),
        ["# a", "-- a", "<!-- a -->", "// a"]
    );
    let indexer = IdIndexer::new(languages.languages());
    let found = indexer.index(&IndexInput {
        file: FileId::new(0),
        path: std::path::Path::new("Main.java"),
        content: b"class Main { String s = \"Main\"; } // Main",
    });
    assert_eq!(
        found.get(b"Main".as_slice()).map(|v| v[0]),
        Some(place::CODE | place::STRING | place::COMMENT)
    );
}

#[test]
fn a_file_is_indented_with_tabs_when_its_language_says_so() {
    let languages = Languages::default();
    let payload =
        json!({ "id": "make", "filenames": ["Makefile"], "extensions": [".mk"], "tabs": true });
    languages.add(language_def(&plugin("org.example.make"), &payload).expect("valid"));
    let java = json!({ "id": "java", "extensions": [".java"] });
    languages.add(language_def(&plugin("org.example.java"), &java).expect("valid"));
    let tabs = |path: &str| languages.tabs_at(std::path::Path::new(path));
    assert!(tabs("/p/makefile"));
    assert!(tabs("/p/rules.MK"));
    assert!(!tabs("/p/App.java"));
    assert!(!tabs("/p/notes.txt"));
}

#[test]
fn a_file_has_the_comments_of_the_first_language_that_says_any() {
    let languages = Languages::default();
    let owner = plugin("org.example.lang");
    for payload in [
        json!({ "id": "a", "extensions": [".x"] }),
        json!({ "id": "b", "extensions": [".x"], "lineComments": ["#", ";"] }),
        json!({ "id": "c", "extensions": [".y"], "blockComments": [["<!--", "-->"]] }),
    ] {
        languages.add(language_def(&owner, &payload).expect("valid"));
    }
    let at = |path: &str| languages.comments_at(std::path::Path::new(path));
    assert_eq!(at("one.x"), (Some("#".into()), None));
    assert_eq!(at("one.y"), (None, Some(("<!--".into(), "-->".into()))));
    assert_eq!(at("one.z"), (None, None));
}

#[test]
fn languages_are_listed_by_the_name_users_read() {
    let languages = Languages::default();
    let add = |id: &str, payload: serde_json::Value| {
        languages.add(language_def(&plugin(id), &payload).expect("language"));
    };
    add(
        "com.example.a",
        json!({ "id": "toy", "extensions": [".toy"], "product": "Toy Script" }),
    );
    add(
        "com.example.b",
        json!({ "id": "toy", "extensions": [".toy", ".t"] }),
    );
    add(
        "com.example.c",
        json!({ "id": "ada", "extensions": [".ada"] }),
    );
    let wanted = json!({ "languages": [
        { "id": "ada", "name": "Ada", "extensions": [".ada"] },
        { "id": "toy", "name": "Toy Script", "extensions": [".toy", ".t"] },
    ] });
    assert_eq!(languages.listed(), wanted);
}
