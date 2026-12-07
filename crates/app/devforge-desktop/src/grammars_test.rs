use std::path::{Path, PathBuf};

use devforge_base::PluginId;

use super::{GrammarDef, GrammarInfo, Grammars};

fn def(scope: &str, extensions: &[&str], filenames: &[&str], file: PathBuf) -> GrammarDef {
    GrammarDef {
        plugin: PluginId::parse("org.devlive.devforge.textmate").expect("id"),
        language: scope.rsplit('.').next().expect("language").to_string(),
        scope_name: scope.to_string(),
        file,
        extensions: extensions.iter().map(ToString::to_string).collect(),
        filenames: filenames.iter().map(ToString::to_string).collect(),
    }
}

fn scope(grammars: &Grammars, path: &str) -> Option<String> {
    grammars
        .for_path(Path::new(path))
        .map(|info| info.scope_name)
}

#[test]
fn files_match_by_name_then_by_longest_ending() {
    let grammars = Grammars::new();
    grammars.add(def("source.xml", &[".xml"], &[], PathBuf::new()));
    grammars.add(def(
        "source.maven",
        &[".pom.xml"],
        &["pom.xml"],
        PathBuf::new(),
    ));
    grammars.add(def("source.docker", &[], &["Dockerfile"], PathBuf::new()));
    assert_eq!(
        scope(&grammars, "/w/pom.xml").as_deref(),
        Some("source.maven")
    );
    assert_eq!(
        scope(&grammars, "/w/app.pom.xml").as_deref(),
        Some("source.maven")
    );
    assert_eq!(
        scope(&grammars, "/w/Layout.XML").as_deref(),
        Some("source.xml")
    );
    assert_eq!(
        scope(&grammars, "/w/dockerfile").as_deref(),
        Some("source.docker")
    );
    assert_eq!(
        scope(&grammars, "/w/.xml"),
        None,
        "an ending alone is not a name"
    );
    assert_eq!(scope(&grammars, "/w/readme"), None);
    assert_eq!(
        grammars.for_path(Path::new("a.xml")),
        Some(GrammarInfo {
            language: "xml".into(),
            scope_name: "source.xml".into()
        })
    );
}

#[test]
fn serves_grammar_text_and_forgets_a_plugin() {
    let dir = tempfile::tempdir().expect("temp");
    let file = dir.path().join("demo.json");
    std::fs::write(&file, r#"{"scopeName": "source.demo", "patterns": []}"#).expect("write");
    let grammars = Grammars::new();
    grammars.add(def("source.demo", &[".demo"], &[], file));
    assert!(
        grammars
            .content("source.demo")
            .expect("content")
            .contains("source.demo")
    );
    assert_eq!(
        grammars.content("source.none").expect_err("unknown").code(),
        "grammar.unknown"
    );
    grammars.remove_plugin(&PluginId::parse("org.devlive.devforge.textmate").expect("id"));
    assert_eq!(scope(&grammars, "x.demo"), None);
}
