use std::path::{Path, PathBuf};

use super::{canonical, file_name_is, plain};

#[test]
fn canonical_paths_are_absolute_and_plain() {
    let folder = std::env::temp_dir();
    let found = canonical(&folder).expect("canonical");
    assert!(found.is_absolute());
    assert!(
        !found.to_string_lossy().starts_with(r"\\?\"),
        "{}",
        found.display()
    );
    assert!(canonical(Path::new("surely/not/here")).is_err());
}

#[test]
fn only_verbatim_prefixes_are_rewritten() {
    assert_eq!(plain(Path::new("/work/app")), PathBuf::from("/work/app"));
    assert_eq!(plain(Path::new("relative/a")), PathBuf::from("relative/a"));
    if cfg!(windows) {
        assert_eq!(
            plain(Path::new(r"\\?\C:\Users\a\b.txt")),
            PathBuf::from(r"C:\Users\a\b.txt")
        );
        assert_eq!(
            plain(Path::new(r"\\?\UNC\server\share\a")),
            PathBuf::from(r"\\server\share\a")
        );
        assert_eq!(
            plain(Path::new(r"\\.\pipe\x")),
            PathBuf::from(r"\\.\pipe\x")
        );
    }
}

#[test]
fn declared_names_are_whole_or_have_any_ending() {
    assert!(file_name_is("Dockerfile", "dockerfile"));
    assert!(!file_name_is("Dockerfile", "Dockerfile.dev"));
    assert!(file_name_is("Dockerfile.*", "Dockerfile.dev"));
    for other in ["Dockerfile", "Dockerfile.", "MyDockerfile.dev"] {
        assert!(!file_name_is("Dockerfile.*", other), "{other}");
    }
}
