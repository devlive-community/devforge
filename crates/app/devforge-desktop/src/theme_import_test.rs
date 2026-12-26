use std::fs;

use super::{Color, plain_json, read};
use crate::themes::{Base, is_color};

#[test]
fn comments_and_spare_commas_are_left_out() {
    let text = r#"{ // a line, "quoted"
        "a": [1, 2, /* two */ ], "b": "// no \" comment, }", }"#;
    let value: serde_json::Value = serde_json::from_str(&plain_json(text)).expect("json");
    assert_eq!(value["a"], serde_json::json!([1, 2]));
    assert_eq!(value["b"], "// no \" comment, }");
}

#[test]
fn a_json_theme_colors_the_window_and_the_code() {
    let dir = tempfile::tempdir().expect("dir");
    fs::write(
        dir.path().join("base.json"),
        r##"{"type": "dark", "colors": {"editor.background": "#102030", "editor.foreground": "#eee"},
            "tokenColors": [{"scope": "comment", "settings": {"foreground": "#111111"}}]}"##,
    )
    .expect("base");
    let file = dir.path().join("Night-color-theme.json");
    fs::write(
        &file,
        r##"{
            "include": "./base.json",
            "colors": {"button.background": "#ff8800", "panel.border": "#00000000", "terminal.ansiRed": "#f00"},
            "tokenColors": [
                {"scope": "keyword, storage", "settings": {"foreground": "#aa0000"}},
                {"scope": ["keyword.control"], "settings": {"foreground": "#bb0000", "fontStyle": "bold"}},
                {"scope": ["entity.name"], "settings": {"foreground": "#00cc00"}},
                {"scope": "entity.name.function.special", "settings": {"foreground": "#0000dd"}},
                {"scope": "source.x comment", "settings": {"foreground": "#222222"}},
            ],
        }"##,
    )
    .expect("theme");
    let theme = read(&file).expect("theme");
    assert_eq!((theme.name.as_str(), theme.base), ("Night", Base::Dark));
    let color = |token: &str| theme.colors[token].as_str();
    assert_eq!(color("surface"), "#102030");
    assert_eq!(color("fg"), "#eeeeee");
    assert_eq!(color("primary"), "#ff8800");
    assert_eq!(color("ansi-red"), "#ff0000");
    assert_eq!(color("danger"), "#ff0000");
    assert_eq!(color("syntax-keyword"), "#bb0000");
    assert_eq!(color("syntax-annotation"), "#aa0000");
    assert_eq!(color("syntax-function"), "#00cc00");
    assert_eq!(color("syntax-comment"), "#111111");
    assert_eq!(color("syntax-string"), "#eeeeee", "the text's");
    assert_ne!(color("border"), "#102030", "a hidden line shows");
    for (token, color) in &theme.colors {
        assert!(is_color(color), "{token}: {color}");
    }
}

#[test]
fn a_textmate_theme_is_read_too() {
    let dir = tempfile::tempdir().expect("dir");
    let file = dir.path().join("day.tmTheme");
    fs::write(
        &file,
        r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
  <key>name</key><string>Day</string>
  <key>settings</key><array>
    <dict><key>settings</key><dict>
      <key>background</key><string>#FAFAFA</string><key>foreground</key><string>#202020</string>
    </dict></dict>
    <dict><key>scope</key><string>string</string><key>settings</key><dict>
      <key>foreground</key><string>#008800</string>
    </dict></dict>
  </array>
</dict></plist>"#,
    )
    .expect("theme");
    let theme = read(&file).expect("theme");
    assert_eq!((theme.name.as_str(), theme.base), ("Day", Base::Light));
    assert_eq!(theme.colors["surface"], "#fafafa");
    assert_eq!(theme.colors["syntax-string"], "#008800");
}

#[test]
fn other_files_are_refused() {
    let dir = tempfile::tempdir().expect("dir");
    let file = dir.path().join("x.json");
    let code = |text: &str| {
        fs::write(&file, text).expect("write");
        read(&file).expect_err("no theme").code().to_string()
    };
    assert_eq!(code("{\"name\": \"x\"}"), "theme.import.unknown");
    assert_eq!(code("[1]"), "theme.import.unknown");
    assert_eq!(code("{"), "theme.import.unreadable");
    assert_eq!(code("<plist"), "theme.import.unreadable");
    assert_eq!(code("{\"include\": \"x.json\"}"), "theme.import.unreadable");
    let gone = read(&dir.path().join("gone.json")).expect_err("gone");
    assert_eq!(gone.code(), "theme.import.unreadable");
}

#[test]
fn colors_are_read_and_mixed() {
    assert_eq!(
        Color::parse("#abc").map(Color::text).as_deref(),
        Some("#aabbcc")
    );
    assert_eq!(
        Color::parse("#11223344").map(Color::text).as_deref(),
        Some("#11223344")
    );
    assert_eq!(Color::parse("red"), None);
    let half = Color([255, 255, 255, 128]).over(Color([0, 0, 0, 255]));
    assert_eq!(half.text(), "#808080");
}
