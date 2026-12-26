use std::path::Path;
use std::sync::{Arc, Mutex};

use devforge_base::{Error, PluginId};
use serde_json::{Value, json};

use super::{ANALYZE, Highlight, ProviderDef, STRUCTURE_POINT, Span, Structures, provider_def};
use crate::decorations::Severity;
use crate::documents::Documents;

fn plugin(name: &str) -> PluginId {
    PluginId::parse(&format!("com.example.{name}")).expect("id")
}

fn def(name: &str, extensions: &[&str], filenames: &[&str]) -> ProviderDef {
    ProviderDef {
        plugin: plugin(name),
        language: name.into(),
        implementation: "structure".into(),
        extensions: extensions.iter().map(|e| e.to_string()).collect(),
        filenames: filenames.iter().map(|f| f.to_string()).collect(),
        within: None,
    }
}

#[test]
fn a_whole_name_wins_then_the_longest_ending() {
    let structures = Structures::new();
    structures.add(def("short", &[".xml"], &[]));
    structures.add(def("long", &[".pom.xml"], &[]));
    structures.add(def("named", &[], &["Build.XML"]));
    let pick = |name: &str| structures.provider_for(Path::new(name)).map(|d| d.plugin);
    assert_eq!(pick("a/b.xml"), Some(plugin("short")));
    assert_eq!(pick("a/app.pom.xml"), Some(plugin("long")));
    assert_eq!(pick("a/build.xml"), Some(plugin("named")));
    assert_eq!(pick("a/.xml"), None);
    assert_eq!(pick("a/b.txt"), None);

    structures.remove_plugin(&plugin("named"));
    assert_eq!(pick("a/build.xml"), Some(plugin("short")));
}

#[test]
fn a_contribution_needs_code() {
    let id = plugin("sample");
    let parsed = provider_def(
        &id,
        &json!({"id": "sample", "extensions": [".s"], "impl": "structure"}),
    )
    .expect("valid");
    assert_eq!(parsed, def("sample", &[".s"], &[]));
    let error = provider_def(&id, &json!({"extensions": [".s"]})).expect_err("no impl");
    assert_eq!(error.code(), "plugin.contribution.invalid");
    assert_eq!(
        STRUCTURE_POINT,
        "org.devlive.devforge.platform.languageStructure"
    );
}

#[test]
fn the_answer_arrives_in_utf16_and_bad_ranges_are_left_out() {
    let dir = tempfile::tempdir().expect("temp");
    let file = dir.path().join("a.xml");
    // "é" is two bytes and one UTF-16 unit.
    std::fs::write(&file, "<é>\n  <b/>\n</é>").expect("write");
    let documents = Documents::new().expect("documents");
    let opened = documents.open("project-1", &file).expect("open");
    let snapshot = documents.manager().snapshot(opened.id).expect("snapshot");

    let structures = Structures::new();
    structures.add(def("sample", &[".xml"], &[]));
    let seen: Arc<Mutex<Vec<(String, String, Value)>>> = Arc::default();
    let log = Arc::clone(&seen);
    structures.set_caller(move |plugin, implementation, method, args| {
        log.lock().expect("log").push((
            plugin.to_string(),
            implementation.to_string(),
            args.clone(),
        ));
        assert_eq!(method, ANALYZE);
        Ok(json!({
            "folds": [[0, 17], [2, 1]],
            "outline": [{
                "name": "é", "kind": "element", "start": 0, "end": 17,
                "children": [{"name": "b", "kind": "element", "start": 7, "end": 11}]
            }],
            "pairs": [{"open": [1, 3], "close": [14, 16]}],
            "ranges": [[0, 17], [2, 3]],
            "diagnostics": [
                {"start": 7, "end": 11, "severity": "warning", "key": "sample.empty", "params": {"name": "b"}},
                {"start": 0, "end": 99, "severity": "error", "key": "sample.out"}
            ],
            // A range inside "é", one past the end, and an unpaired last offset.
            "highlights": [{"style": "keyword", "spans": [1, 3, 7, 8, 2, 3, 0, 99, 14]}]
        }))
    });

    let structure = structures.analyze(&snapshot).expect("analyze");
    let (who, implementation, args) = seen.lock().expect("log")[0].clone();
    assert_eq!(who, "com.example.sample");
    assert_eq!(implementation, "structure");
    assert_eq!(args["text"], "<é>\n  <b/>\n</é>");
    assert_eq!(args["version"], 0);

    assert_eq!(structure.plugin, Some(plugin("sample")));
    assert_eq!(structure.folds, vec![Span { from: 0, to: 15 }]);
    assert_eq!(structure.outline[0].to, 15);
    assert_eq!(structure.outline[0].children[0].from, 6);
    assert_eq!(structure.pairs[0].open, Span { from: 1, to: 2 });
    assert_eq!(structure.pairs[0].close, Span { from: 13, to: 14 });
    // Byte 2 is inside "é".
    assert_eq!(structure.ranges, vec![Span { from: 0, to: 15 }]);
    assert_eq!(structure.diagnostics.len(), 1);
    assert_eq!(structure.diagnostics[0].severity, Severity::Warning);
    assert_eq!(structure.diagnostics[0].key, "sample.empty");
    assert_eq!(structure.diagnostics[0].params["name"], "b");
    assert_eq!(
        structure.highlights,
        Some(vec![Highlight {
            style: "keyword".into(),
            spans: vec![1, 2, 6, 7],
        }])
    );
}

#[test]
fn files_no_provider_takes_get_no_structure_and_failures_pass_on() {
    let dir = tempfile::tempdir().expect("temp");
    let file = dir.path().join("a.txt");
    std::fs::write(&file, "text").expect("write");
    let documents = Documents::new().expect("documents");
    let opened = documents.open("project-1", &file).expect("open");
    let snapshot = documents.manager().snapshot(opened.id).expect("snapshot");

    let structures = Structures::new();
    structures.set_caller(|_, _, _, _| Err(Error::new("plugin.not-running")));
    let structure = structures.analyze(&snapshot).expect("empty");
    assert_eq!(structure.plugin, None);
    assert!(structure.folds.is_empty() && structure.outline.is_empty());
    assert_eq!(
        structure.highlights, None,
        "the page keeps its own coloring"
    );

    structures.add(def("sample", &[".txt"], &[]));
    let error = structures.analyze(&snapshot).expect_err("fails");
    assert_eq!(error.code(), "plugin.not-running");
}

#[test]
fn a_host_s_injections_are_read_by_the_provider_of_their_language() {
    let dir = tempfile::tempdir().expect("temp");
    let file = dir.path().join("a.yaml");
    std::fs::write(&file, "k: |\n  [1, x]\n").expect("write");
    let documents = Documents::new().expect("documents");
    let opened = documents.open("project-1", &file).expect("open");
    let snapshot = documents.manager().snapshot(opened.id).expect("snapshot");

    let structures = Structures::new();
    structures.add(def("host", &[".yaml"], &[]));
    structures.add(def("guest", &[".guest"], &[]));
    structures.add_injector(
        crate::injection::injector_def(
            &plugin("guest"),
            &json!({"host": "host", "language": "guest", "place": "value", "pattern": "k"}),
        )
        .expect("injector"),
    );
    let seen: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
    let log = Arc::clone(&seen);
    structures.set_caller(move |plugin, _, _, args| {
        log.lock()
            .expect("log")
            .push((plugin.to_string(), args.clone()));
        if plugin.as_str() == "com.example.host" {
            return Ok(json!({
                "highlights": [{"style": "string", "spans": [3, 14]}],
                "injections": [
                    {"language": "guest", "pieces": [[7, 14]]},
                    {"language": "nobody", "pieces": [[7, 14]]}
                ]
            }));
        }
        Ok(json!({
            "diagnostics": [{"start": 4, "end": 5, "severity": "error", "key": "guest.word"}],
            "highlights": [{"style": "number", "spans": [1, 2]}]
        }))
    });

    let structure = structures.analyze(&snapshot).expect("analyze");
    let seen = seen.lock().expect("log").clone();
    assert_eq!(seen.len(), 2, "no provider reads the language nobody");
    assert_eq!(
        seen[0].1["injectors"],
        json!([{"language": "guest", "place": "value", "pattern": "k"}])
    );
    assert_eq!(seen[1].0, "com.example.guest");
    assert_eq!(seen[1].1["text"], "[1, x]\n");
    assert_eq!(seen[1].1["injected"], true);
    assert!(
        seen[1].1["path"]
            .as_str()
            .is_some_and(|p| p.ends_with("a.yaml#0"))
    );

    assert_eq!(structure.plugin, Some(plugin("host")));
    assert_eq!(structure.injected, vec![plugin("guest")]);
    assert_eq!(structure.diagnostics[0].from, 11);
    assert_eq!(structure.diagnostics[0].plugin, Some(plugin("guest")));
    let colors = structure.highlights.expect("colors");
    assert_eq!(colors[0].spans, vec![3, 7]);
    assert_eq!(colors[1].style, "number");
    assert_eq!(colors[1].spans, vec![8, 9]);

    structures.remove_plugin(&plugin("guest"));
    let structure = structures.analyze(&snapshot).expect("analyze");
    assert!(structure.injected.is_empty());
}

#[test]
fn a_provider_for_a_place_goes_first_there_and_nowhere_else() {
    let dir = tempfile::tempdir().expect("dir");
    let chart = dir.path().join("web");
    std::fs::create_dir_all(chart.join("templates/tests")).expect("folders");
    std::fs::write(chart.join("Chart.yaml"), "name: web").expect("written");
    let mut placed = def("placed", &[".yaml"], &[]);
    placed.within = Some(devforge_base::path::Within {
        beside: "Chart.yaml".into(),
        folder: "templates".into(),
    });
    let defs = [def("plain", &[".yaml"], &["named.yaml"]), placed];
    let picked = |path: std::path::PathBuf| {
        let found = super::pick(&defs, &path).expect("a provider");
        found.plugin == defs[1].plugin
    };
    assert!(picked(chart.join("templates/a.yaml")));
    assert!(picked(chart.join("templates/named.yaml")));
    assert!(picked(chart.join("templates/tests/a.yaml")));
    assert!(!picked(chart.join("values.yaml")));
    assert!(!picked(dir.path().join("templates/a.yaml")));
}
