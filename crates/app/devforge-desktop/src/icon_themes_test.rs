use std::fs;

use devforge_base::PluginId;

use super::{IconThemeDef, IconThemeInfo, IconThemes, read};

const SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>\n";

fn set(files: &[(&str, &str)], json: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("temp");
    fs::create_dir(dir.path().join("icons")).expect("icons");
    for (name, text) in files {
        fs::write(dir.path().join("icons").join(name), text).expect("icon");
    }
    let file = dir.path().join("set.json");
    fs::write(&file, json).expect("set");
    (dir, file)
}

#[test]
fn a_set_is_read_with_the_pictures_it_names() {
    let (_dir, file) = set(
        &[
            ("file.svg", SVG),
            ("folder.svg", SVG),
            ("src.svg", SVG),
            ("src-open.svg", SVG),
            ("java.svg", SVG),
            ("symbol.svg", SVG),
            ("unused.svg", SVG),
        ],
        r#"{"icons": "icons", "file": "file", "folder": "folder",
            "extensions": {"Java": "java"}, "folders": {"src": "src"},
            "symbols": {"typeParameter": "symbol"}}"#,
    );
    let icons = read(&file).expect("set");
    let names: Vec<&String> = icons.pictures.keys().collect();
    assert_eq!(
        names,
        ["file", "folder", "java", "src", "src-open", "symbol"]
    );
    assert_eq!(icons.symbols["typeParameter"], "symbol");
    assert_eq!(icons.extensions["java"], "java");
    assert_eq!(icons.pictures["java"], SVG.trim());
}

#[test]
fn a_set_with_a_missing_or_foreign_picture_is_refused() {
    let json = r#"{"icons": "icons", "file": "file", "folder": "folder"}"#;
    for files in [
        vec![("file.svg", SVG)],
        vec![("file.svg", SVG), ("folder.svg", "<html></html>")],
    ] {
        let (_dir, file) = set(&files, json);
        let error = read(&file).expect_err("invalid");
        assert_eq!(error.code(), "icon-theme.invalid");
    }
    let outside = r#"{"icons": "icons", "file": "../file", "folder": "folder"}"#;
    let (_dir, file) = set(&[("folder.svg", SVG)], outside);
    assert!(read(&file).is_err());
    let outside = r#"{"icons": "..", "file": "file", "folder": "folder"}"#;
    let (_dir, file) = set(&[("file.svg", SVG), ("folder.svg", SVG)], outside);
    assert!(read(&file).is_err());
}

#[test]
fn sets_come_and_go_with_their_plugin() {
    let (_dir, file) = set(
        &[("file.svg", SVG), ("folder.svg", SVG)],
        r#"{"icons": "icons", "file": "file", "folder": "folder"}"#,
    );
    let themes = IconThemes::default();
    let plugin = PluginId::parse("org.example.icons").expect("id");
    themes.add(IconThemeDef {
        info: IconThemeInfo {
            id: "org.example.icons.a".into(),
            plugin: plugin.clone(),
            label: "a".into(),
        },
        icons: read(&file).expect("set"),
    });
    assert_eq!(themes.list().len(), 1);
    assert!(themes.icons("org.example.icons.a").is_ok());
    themes.remove_plugin(&plugin);
    let error = themes.icons("org.example.icons.a").expect_err("gone");
    assert_eq!(error.code(), "icon-theme.unknown");
}
