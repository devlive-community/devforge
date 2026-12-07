use tauri::Theme;

use super::{BOOT_GLOBAL, Boot, ThemePreference, View, background, boot_script};
use crate::projects::ProjectInfo;

fn boot(theme: ThemePreference) -> Boot {
    Boot {
        os: "linux".into(),
        theme,
        view: View::Welcome,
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
            .with_theme(ThemePreference::Dark)
            .theme,
        ThemePreference::Dark
    );
}
