use super::*;

#[test]
fn each_system_has_its_file() {
    let of = |os, arch| file("271.1", os, arch);
    assert_eq!(
        of("macos", "aarch64").as_deref(),
        Some("kotlin-server-271.1-aarch64.sit")
    );
    assert_eq!(
        of("linux", "x86_64").as_deref(),
        Some("kotlin-server-271.1.tar.gz")
    );
    assert_eq!(
        of("windows", "aarch64").as_deref(),
        Some("kotlin-server-271.1-aarch64.win.zip")
    );
    assert_eq!(of("freebsd", "x86_64"), None);
}

#[test]
fn the_downloaded_server_says_what_starts_it() {
    let dir = tempfile::tempdir().expect("dir");
    let folder = dir.path().join("kotlin-server/271.1");
    std::fs::create_dir_all(folder.join("bin")).expect("folder");
    let about = r#"{"launch": [{"launcherPath": "bin/server"}]}"#;
    std::fs::write(folder.join(ABOUT), about).expect("about");
    assert_eq!(here(dir.path()), None, "its program is not there");
    std::fs::write(folder.join("bin/server"), "").expect("program");
    assert_eq!(here(dir.path()), Some(folder.join("bin/server")));
}
