use tauri::Theme;

use super::{BOOT_GLOBAL, Boot, ThemePreference, background, boot_script};

fn boot(theme: ThemePreference) -> Boot {
    Boot {
        os: "linux".into(),
        theme,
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
            r#"window.{BOOT_GLOBAL} = {{"os":"linux","theme":"system"}};"#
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
