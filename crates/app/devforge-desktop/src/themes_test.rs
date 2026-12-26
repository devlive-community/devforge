use std::fs;

use devforge_base::PluginId;
use serde_json::json;

use super::{Base, ThemeDef, ThemeInfo, Themes, background, is_color, read_colors};

#[test]
fn accepts_only_colors() {
    for good in [
        "#fff",
        "#ffff",
        "#1b1d22",
        "#1b1d22cc",
        "rgb(0 0 0 / 0.5)",
        "rgba(1, 2, 3, 0.4)",
        "hsl(210deg 40% 20%)",
    ] {
        assert!(is_color(good), "{good}");
    }
    for bad in [
        "red",
        "#12",
        "#ggg",
        "rgb()",
        "rgb(0 0 0); } body { x",
        "url(a)",
        "var(--df-bg)",
        "rgb(1 2 3",
    ] {
        assert!(!is_color(bad), "{bad}");
    }
}

#[test]
fn reads_theme_files() {
    let dir = tempfile::tempdir().expect("dir");
    let file = dir.path().join("theme.json");
    fs::write(
        &file,
        r##"{"colors": {"bg": "#000000", "syntax-keyword": "#ffd700"}}"##,
    )
    .expect("write");
    let colors = read_colors(&file).expect("colors");
    assert_eq!(colors["syntax-keyword"], "#ffd700");
    assert_eq!(background(&colors), Some((0, 0, 0)));

    for bad in [
        r##"{"colors": {"Bg": "#000"}}"##,
        r##"{"colors": {"bg-": "#000"}}"##,
        r##"{"colors": {"bg": "black"}}"##,
        r##"{"colors": {}, "fonts": {}}"##,
        "{",
    ] {
        fs::write(&file, bad).expect("write");
        assert_eq!(
            read_colors(&file).expect_err(bad).code(),
            "theme.invalid",
            "{bad}"
        );
    }
    assert_eq!(
        read_colors(&dir.path().join("missing.json"))
            .expect_err("missing")
            .code(),
        "theme.invalid"
    );
}

#[test]
fn lists_themes_and_announces_changes() {
    let plugin = PluginId::parse("org.example.themes").expect("id");
    let themes = Themes::new();
    let (page, core) = devforge_protocol::in_proc_pair();
    themes.listen(core);
    themes.add(ThemeDef {
        info: ThemeInfo {
            id: format!("{plugin}.contrast"),
            plugin: plugin.clone(),
            label: "theme.contrast".into(),
            name: None,
            base: Base::Dark,
        },
        colors: [("bg".to_string(), "#000000".to_string())].into(),
    });
    assert_eq!(themes.list().len(), 1);
    let colors = themes
        .colors("org.example.themes.contrast")
        .expect("colors");
    assert_eq!(colors.base, Base::Dark);
    assert_eq!(
        serde_json::to_value(&colors).expect("json"),
        json!({"base": "dark", "colors": {"bg": "#000000"}})
    );
    assert_eq!(
        themes.colors("nope").expect_err("unknown").code(),
        "theme.unknown"
    );
    assert!(
        page.recv_frame(Some(std::time::Duration::from_secs(1)))
            .expect("frame")
            .is_some()
    );

    themes.remove_plugin(&plugin);
    assert!(themes.list().is_empty());
    assert!(
        page.recv_frame(Some(std::time::Duration::from_secs(1)))
            .expect("frame")
            .is_some()
    );
}

#[test]
fn the_user_s_own_themes_are_kept_and_removed() {
    let dir = tempfile::tempdir().expect("dir");
    let file = dir.path().join("x.json");
    let write = |name: &str, background: &str| {
        let theme = json!({"name": name, "colors": {"editor.background": background}});
        fs::write(&file, theme.to_string()).expect("theme");
    };
    let folder = dir.path().join("config/themes");
    let themes = Themes::new();
    themes.load_own(folder.clone());
    write("Deep Sea", "#001122");
    let id = themes.import(&file).expect("imported");
    assert_eq!(id, "own.t-deep-sea");
    // One of the same name is the same theme, anew; another gets a place of its own.
    write("Deep Sea", "#003344");
    assert_eq!(themes.import(&file).expect("again"), id);
    write("Deep-Sea", "#ffffff");
    assert_eq!(themes.import(&file).expect("other"), "own.t-deep-sea-2");
    write("深海", "#001122");
    assert_eq!(themes.import(&file).expect("other"), "own.theme");

    fs::write(folder.join("broken.json"), "{").expect("broken");
    let later = Themes::new();
    later.load_own(folder.clone());
    assert_eq!(later.list().len(), 3);
    let kept = later.colors(&id).expect("kept");
    assert_eq!(
        (kept.base, kept.colors["surface"].as_str()),
        (Base::Dark, "#003344")
    );

    later.remove(&id).expect("removed");
    assert!(!folder.join("t-deep-sea.json").exists());
    for other in [id.as_str(), "own.../x", "org.example.theme"] {
        assert_eq!(
            later.remove(other).expect_err("unknown").code(),
            "theme.unknown"
        );
    }
}
