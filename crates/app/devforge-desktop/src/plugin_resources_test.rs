use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::thread;

use devforge_base::{CancellationToken, PluginId};
use devforge_plugin_manager::{Fetcher, resource_key};
use devforge_plugin_manifest::Manifest;
use serde_json::json;

use super::{Component, DownloadFetcher, PluginResources, ResourceDecl, describe, platform};
use crate::downloads::Downloads;
use crate::settings::SettingsService;

fn resources(root: &std::path::Path) -> PluginResources {
    let platform = PluginId::parse(crate::i18n::PLATFORM).expect("id");
    let settings = Arc::new(SettingsService::new(&platform, None).expect("settings"));
    PluginResources::new(
        root.to_path_buf(),
        Arc::new(Downloads::new(Arc::clone(&settings))),
        settings,
    )
    .expect("resources")
}

fn manifest() -> Manifest {
    Manifest::parse(
        r#"schema = 1
[plugin]
id = "com.example.sample"
name = "plugin.name"
version = "1.0.0"
[compatibility]
platform = ">=0.1.0"
[[resources]]
id = "server"
version = "1.2"
kind = "archive"
url = "https://example.com/server-1.2.tar.gz"
sha256 = "0000000000000000000000000000000000000000000000000000000000000000"
size = 10
"#,
    )
    .expect("manifest")
}

#[test]
fn a_present_resource_is_handed_over_and_let_go_with_its_plugin() {
    let temp = tempfile::tempdir().expect("temp");
    let resources = resources(temp.path());
    let manifest = manifest();
    let plugin = manifest.id().clone();
    let decl = manifest.resource("server", &platform()).expect("declared");
    let dir = temp.path().join(resource_key(decl));
    std::fs::create_dir_all(dir.join("bin")).expect("present");

    let answer = resources
        .ensure(&plugin, &manifest, &plugin, json!({ "id": "server" }))
        .expect("ensure");
    assert_eq!(answer["path"], json!(dir));
    assert_eq!(answer["version"], json!("1.2"));
    assert!(
        resources
            .store()
            .references()
            .values()
            .any(|p| p.contains(&plugin))
    );

    let unknown = resources
        .ensure(&plugin, &manifest, &plugin, json!({ "id": "other" }))
        .expect_err("unknown");
    assert_eq!(unknown.code(), "plugin.resource.unknown");

    resources.plugin_removed(&plugin);
    assert!(!dir.exists(), "nobody uses it any more");
}

#[test]
fn bytes_come_through_the_downloader() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!(
        "http://{}/server.tar.gz",
        listener.local_addr().expect("addr")
    );
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut buffer = [0u8; 4096];
            let _ = stream.read(&mut buffer);
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello"
            );
        }
    });
    let temp = tempfile::tempdir().expect("temp");
    let resources = resources(temp.path());
    let plugin = PluginId::parse("com.example.sample").expect("id");
    let fetcher = DownloadFetcher {
        resources: &resources,
        plugin: &plugin,
        task: None,
        size: 5,
    };
    let mut out = Vec::new();
    fetcher
        .fetch(&url, &mut out, &CancellationToken::new())
        .expect("fetch");
    assert_eq!(out, b"hello");
    let left: Vec<_> = std::fs::read_dir(temp.path())
        .expect("dir")
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn a_component_without_a_name_is_told_by_its_file() {
    let decl: ResourceDecl = serde_json::from_value(json!({
        "id": "debug", "version": "1", "kind": "jar", "size": 1, "sha256": "00",
        "url": "https://example.com/a/tool-1.jar",
    }))
    .expect("declaration");
    assert_eq!(describe(&decl, Component::default()).name, "tool-1.jar");
    let named = Component {
        name: "Tool".into(),
        ..Component::default()
    };
    assert_eq!(describe(&decl, named).name, "Tool");
}
