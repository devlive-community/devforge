use tauri::Theme;

use super::{BOOT_GLOBAL, Boot, ThemePreference, View, WindowTheme, background, boot_script};
use crate::projects::ProjectInfo;

fn boot(theme: ThemePreference) -> Boot {
    Boot {
        os: "linux".into(),
        theme,
        colors: None,
        view: View::Welcome,
        remote: None,
    }
}

#[test]
fn the_preference_wins_over_the_system_theme() {
    assert!(boot(ThemePreference::Dark).is_dark(Theme::Light));
    assert!(!boot(ThemePreference::Light).is_dark(Theme::Dark));
    assert!(boot(ThemePreference::System).is_dark(Theme::Dark));
    assert!(!boot(ThemePreference::System).is_dark(Theme::Light));
}

#[test]
fn the_boot_script_defines_the_global_before_using_it() {
    let script = boot_script(&boot(ThemePreference::System));
    let defined = script
        .find(&format!(
            r#"window.{BOOT_GLOBAL} = {{"os":"linux","theme":"system","view":{{"kind":"welcome"}}}};"#
        ))
        .expect("defines the boot global");
    let used = script
        .find(&format!("window.{BOOT_GLOBAL}.theme"))
        .expect("reads the theme");
    assert!(defined < used);
    assert!(script.contains(r#"classList.toggle("dark", dark)"#));
}

#[test]
fn the_background_differs_by_theme() {
    assert_ne!(background(true), background(false));
    assert_eq!(background(false).3, 0xff);
}

#[test]
fn a_project_window_carries_its_project() {
    let boot = Boot::new(View::Project {
        project: ProjectInfo {
            path: "/w/demo".into(),
            name: "demo".into(),
        },
    });
    let data = serde_json::to_value(&boot).expect("boot");
    assert_eq!(
        data["view"],
        serde_json::json!({"kind": "project", "project": {"path": "/w/demo", "name": "demo"}})
    );
}

#[test]
fn the_theme_setting_picks_the_preference() {
    use serde_json::json;
    assert_eq!(
        Boot::theme_from(Some(&json!("dark"))),
        ThemePreference::Dark
    );
    assert_eq!(
        Boot::theme_from(Some(&json!("light"))),
        ThemePreference::Light
    );
    assert_eq!(
        Boot::theme_from(Some(&json!("system"))),
        ThemePreference::System
    );
    assert_eq!(Boot::theme_from(Some(&json!(3))), ThemePreference::System);
    assert_eq!(Boot::theme_from(None), ThemePreference::System);
    assert_eq!(
        Boot::new(View::Welcome)
            .with_theme(WindowTheme {
                preference: ThemePreference::Dark,
                colors: None,
            })
            .theme,
        ThemePreference::Dark
    );
}

#[test]
fn a_contributed_theme_colors_the_first_frame() {
    use crate::themes::{Base, ThemeDef, ThemeInfo, Themes};
    use serde_json::json;
    let themes = Themes::new();
    themes.add(ThemeDef {
        info: ThemeInfo {
            id: "org.example.t.contrast".into(),
            plugin: devforge_base::PluginId::parse("org.example.t").expect("id"),
            label: "t".into(),
            name: None,
            base: Base::Dark,
        },
        colors: [("bg".to_string(), "#010203".to_string())].into(),
    });
    let theme = WindowTheme::resolve(Some(&json!("org.example.t.contrast")), &themes);
    assert_eq!(theme.preference, ThemePreference::Dark);
    let boot = Boot::new(View::Welcome).with_theme(theme);
    assert_eq!(
        boot.background(Theme::Light),
        tauri::window::Color(1, 2, 3, 0xff)
    );
    let script = boot_script(&boot);
    assert!(script.contains(r##""colors":{"bg":"#010203"}"##));
    assert!(script.contains(r#"style.setProperty("--df-" + name"#));

    // A theme that is gone, or a platform one, carries no colors.
    for setting in [json!("org.example.gone"), json!("light")] {
        let theme = WindowTheme::resolve(Some(&setting), &themes);
        assert_eq!(theme.colors, None);
    }
    assert_eq!(
        WindowTheme::resolve(Some(&json!("org.example.gone")), &themes).preference,
        ThemePreference::System
    );
}
