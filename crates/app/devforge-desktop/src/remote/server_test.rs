use super::*;

#[test]
fn a_path_may_start_at_home() {
    let home = Path::new("/home/u");
    let of = |path: &str| folder(path, Some(home));
    assert_eq!(of("~"), home);
    assert_eq!(of("~/w/shop"), Path::new("/home/u/w/shop"));
    assert_eq!(of("/w/~x"), Path::new("/w/~x"));
    assert_eq!(of("~other/w"), Path::new("~other/w"));
}

#[test]
fn settings_are_taken_over_once() {
    let dir = tempfile::tempdir().expect("home");
    let folders = Folders {
        config: Some(dir.path().into()),
        ..Folders::default()
    };
    let start = |settings: &str| Start {
        settings: Some(settings.into()),
        ..Start::default()
    };
    settle(&folders, &start("{}"));
    settle(&folders, &start("{\"other\":1}"));
    let config = dir.path().join("devforge");
    let kept = std::fs::read_to_string(config.join("settings.json")).expect("kept");
    assert_eq!(kept, "{}");
    assert!(!config.join("keymap.json").exists());
}
