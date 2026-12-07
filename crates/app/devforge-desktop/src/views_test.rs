use std::fs;
use std::path::Path;

use devforge_base::PluginId;
use serde_json::{Value, json};

use super::{Source, ViewNode, Views, read_view};

fn plugin() -> PluginId {
    PluginId::parse("org.devlive.devforge.maven").expect("id")
}

const TOML_VIEW: &str = r#"
type = "column"

[[children]]
type = "toolbar"
items = [{ action = "maven.reload" }, { separator = true }, { action = "maven.run" }]

[[children]]
type = "search"
target = "projects"
placeholder = "view.search"

[[children]]
type = "tree"
id = "projects"
item = { text = "name", description = "version", icon = "icon" }
onActivate = { command = "maven.open" }
empty = "view.noProjects"

[[children.source.items]]
id = "app"
name = "app"
version = "1.0"
children = [
  { id = "app/core", name = "core", version = "1.0" },
  { id = "app/web", name = "web", version = "1.0", children = [{ id = "app/web/ui", name = "ui" }] },
]

[[children.source.items]]
id = "lib"
name = "lib"
version = "2.3"
"#;

fn write(dir: &Path, name: &str, text: &str) -> std::path::PathBuf {
    let path = dir.join(name);
    fs::write(&path, text).expect("write");
    path
}

fn names(items: &[Value]) -> Vec<String> {
    items
        .iter()
        .map(|i| {
            let name = i["name"].as_str().unwrap_or_default();
            if i["hasChildren"] == json!(true) {
                format!("{name}+")
            } else {
                name.to_string()
            }
        })
        .collect()
}

#[test]
fn reads_toml_views() {
    let dir = tempfile::tempdir().expect("temp");
    let root = read_view(&write(dir.path(), "projects.toml", TOML_VIEW)).expect("view");
    let ViewNode::Column { children } = &root else {
        panic!("expected a column")
    };
    assert_eq!(children.len(), 3);
    let ViewNode::Tree {
        source,
        on_activate,
        ..
    } = &children[2]
    else {
        panic!("expected a tree")
    };
    assert!(matches!(source, Source::Inline { items } if items.len() == 2));
    assert_eq!(
        on_activate.as_ref().map(|i| i.command.as_str()),
        Some("maven.open")
    );
}

#[test]
fn refuses_unknown_components_fields_and_dangling_searches() {
    let dir = tempfile::tempdir().expect("temp");
    for (name, text) in [
        ("a.json", r#"{"type": "chart"}"#),
        (
            "b.json",
            r#"{"type": "empty", "title": "t", "colour": "red"}"#,
        ),
        (
            "c.json",
            r#"{"type": "column", "children": [{"type": "search", "target": "nowhere"}]}"#,
        ),
        (
            "d.json",
            r#"{"type": "row", "children": [
                {"type": "list", "id": "x", "source": {"items": []}, "item": {"text": "a"}},
                {"type": "list", "id": "x", "source": {"items": []}, "item": {"text": "a"}}]}"#,
        ),
        ("e.yaml", "type: empty"),
    ] {
        let error = read_view(&write(dir.path(), name, text)).expect_err(name);
        assert_eq!(error.code(), "view.invalid", "{name}");
    }
}

fn views() -> Views {
    let dir = tempfile::tempdir().expect("temp");
    let root = read_view(&write(dir.path(), "v.toml", TOML_VIEW)).expect("view");
    let views = Views::new();
    views.add(
        "org.devlive.devforge.maven.projects",
        plugin(),
        root,
        Default::default(),
    );
    views
}

#[test]
fn serves_tree_levels_with_search_and_pages() {
    let views = views();
    let place = "org.devlive.devforge.maven.projects";
    let top = views
        .data("w", place, "projects", None, "", 0, 100)
        .expect("top");
    assert_eq!(names(&top.items), ["app+", "lib"]);
    assert_eq!(top.total, 2);
    assert!(
        top.items[0].get("children").is_none(),
        "children come level by level"
    );

    let app = views
        .data("w", place, "projects", Some("app"), "", 0, 100)
        .expect("children");
    assert_eq!(names(&app.items), ["core", "web+"]);
    let deep = views
        .data("w", place, "projects", Some("app/web"), "", 0, 100)
        .expect("deep");
    assert_eq!(names(&deep.items), ["ui"]);

    // A search keeps the branches that lead to a match.
    let found = views
        .data("w", place, "projects", None, "UI", 0, 100)
        .expect("search");
    assert_eq!(names(&found.items), ["app+"]);
    let below = views
        .data("w", place, "projects", Some("app"), "ui", 0, 100)
        .expect("search below");
    assert_eq!(names(&below.items), ["web+"]);
    let by_version = views
        .data("w", place, "projects", None, "2.3", 0, 100)
        .expect("version");
    assert_eq!(names(&by_version.items), ["lib"]);

    let paged = views
        .data("w", place, "projects", None, "", 1, 1)
        .expect("page");
    assert_eq!(names(&paged.items), ["lib"]);
    assert_eq!(paged.total, 2);
}

#[test]
fn reports_unknown_views_collections_items_and_providers() {
    let views = views();
    let place = "org.devlive.devforge.maven.projects";
    let code = |r: devforge_base::Result<super::Page>| r.expect_err("error").code().to_string();
    assert_eq!(
        code(views.data("w", "nope", "projects", None, "", 0, 1)),
        "view.unknown"
    );
    assert_eq!(
        code(views.data("w", place, "nope", None, "", 0, 1)),
        "view.collection.unknown"
    );
    assert_eq!(
        code(views.data("w", place, "projects", Some("ghost"), "", 0, 1)),
        "view.item.unknown"
    );

    views.add(
        "with-provider",
        plugin(),
        serde_json::from_value(json!({
            "type": "table", "id": "deps", "source": {"provider": "dependencies"},
            "columns": [{"field": "name", "title": "col.name"}]
        }))
        .expect("table"),
        Default::default(),
    );
    assert_eq!(
        code(views.data("w", "with-provider", "deps", None, "", 0, 1)),
        "view.provider.unavailable"
    );

    views.remove_plugin(&plugin());
    assert!(views.get(place).is_none());
}

/// The declarative view sample (plugins/samples/views-demo).
#[test]
fn the_sample_view_reads_and_serves_its_data() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../plugins/samples/views-demo/ui/views/modules.toml");
    let root = read_view(&file).expect("sample view");
    let views = Views::new();
    views.add("demo", plugin(), root, Default::default());
    let modules = views
        .data("w", "demo", "modules", None, "ui", 0, 10)
        .expect("modules");
    assert_eq!(names(&modules.items), ["shop+"]);
    let dependencies = views
        .data("w", "demo", "dependencies", None, "jackson", 0, 10)
        .expect("dependencies");
    assert_eq!(dependencies.total, 1);
}

#[derive(Debug)]
struct Numbers;

impl super::ViewProvider for Numbers {
    fn page(
        &self,
        window: &str,
        parent: Option<&str>,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> devforge_base::Result<super::Page> {
        Ok(super::Page {
            items: vec![json!({"name": format!("{window}:{parent:?}:{query}:{offset}:{limit}")})],
            total: 1,
        })
    }
}

#[test]
fn providers_answer_for_the_window_and_announce_changes() {
    let views = Views::new();
    views.add(
        "numbers",
        plugin(),
        serde_json::from_value(json!({
            "type": "list", "id": "n", "source": {"provider": "test.numbers"}, "item": {"text": "name"},
            "onSelect": {"command": "x.preview"}
        }))
        .expect("list"),
        Default::default(),
    );
    views.add_provider("test.numbers", std::sync::Arc::new(Numbers));
    let page = views
        .data("project-2", "numbers", "n", None, "q", 5, 9999)
        .expect("page");
    assert_eq!(page.items[0]["name"], "project-2:None:q:5:500");

    let (endpoint, core) = devforge_protocol::in_proc_pair();
    views.listen(core);
    views.provider_changed("other.provider");
    views.provider_changed("test.numbers");
    let frame = endpoint
        .recv_frame(Some(std::time::Duration::from_secs(5)))
        .expect("receive")
        .expect("frame");
    let devforge_protocol::Frame::Text(text) = frame else {
        panic!("text")
    };
    let message = devforge_protocol::decode(&text).expect("decode");
    let devforge_protocol::Message::Notification { method, params } = message else {
        panic!("notification")
    };
    assert_eq!(method, super::CHANGED);
    assert_eq!(params, json!({"view": "numbers"}));
}

/// Answers for plugins' own providers with what it was asked.
#[derive(Debug)]
struct OwnProviders;

impl super::PluginProviders for OwnProviders {
    fn page(
        &self,
        plugin: &PluginId,
        window: &str,
        provider: &str,
        parent: Option<&str>,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> devforge_base::Result<super::Page> {
        Ok(super::Page {
            items: vec![json!({
                "name": format!("{plugin}:{window}:{provider}:{parent:?}:{query}:{offset}:{limit}")
            })],
            total: 1,
        })
    }
}

fn next_change(endpoint: &devforge_protocol::Endpoint) -> Option<Value> {
    let frame = endpoint
        .recv_frame(Some(std::time::Duration::from_millis(300)))
        .ok()??;
    let devforge_protocol::Frame::Text(text) = frame else {
        panic!("text")
    };
    match devforge_protocol::decode(&text).expect("decode") {
        devforge_protocol::Message::Notification { params, .. } => Some(params),
        other => panic!("notification, got {other:?}"),
    }
}

#[test]
fn a_view_takes_data_its_platform_does_not_offer_from_its_own_plugin() {
    let views = Views::new();
    let list = |provider: &str| {
        serde_json::from_value(json!({
            "type": "list", "id": "n", "source": {"provider": provider}, "item": {"text": "name"}
        }))
        .expect("list")
    };
    views.add("own", plugin(), list("files"), Default::default());
    let other = PluginId::parse("org.example.other").expect("id");
    views.add("other", other.clone(), list("files"), Default::default());
    views.add(
        "platform",
        plugin(),
        list("test.numbers"),
        Default::default(),
    );
    views.add_provider("test.numbers", std::sync::Arc::new(Numbers));

    assert_eq!(
        views
            .data("w1", "own", "n", None, "", 0, 10)
            .expect_err("no plugin providers yet")
            .code(),
        "view.provider.unavailable"
    );
    views.set_plugin_providers(std::sync::Arc::new(OwnProviders));
    let page = views
        .data("w1", "own", "n", Some("src"), "q", 2, 10)
        .expect("page");
    assert_eq!(
        page.items[0]["name"],
        format!("{}:w1:files:Some(\"src\"):q:2:10", plugin())
    );
    // A provider the platform offers is never asked of the plugin.
    let page = views
        .data("w1", "platform", "n", None, "", 0, 10)
        .expect("page");
    assert_eq!(page.items[0]["name"], "w1:None::0:10");

    // A plugin's change reaches only the views of that plugin using that provider.
    let (endpoint, core) = devforge_protocol::in_proc_pair();
    views.listen(core);
    views.plugin_provider_changed(&plugin(), "test.numbers");
    views.plugin_provider_changed(&other, "files");
    assert_eq!(next_change(&endpoint), Some(json!({"view": "other"})));
    views.plugin_provider_changed(&plugin(), "files");
    assert_eq!(next_change(&endpoint), Some(json!({"view": "own"})));
    assert_eq!(next_change(&endpoint), None);
}
