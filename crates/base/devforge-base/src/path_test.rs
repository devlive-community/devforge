use std::path::{Path, PathBuf};

use super::{Treated, canonical, file_name_is, plain, treated_by};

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

#[test]
fn files_are_treated_as_the_kind_the_user_chose() {
    let treated = |kind: &str, ending: &str| Treated {
        kind: kind.into(),
        ending: ending.into(),
    };
    let kinds = [treated(".a", ".json"), treated("rules", ".yaml")];
    for (path, by) in [
        ("p/x.A", "p/x.json"),
        ("p/RULES", "p/rules.yaml"),
        ("p/x.ab", "p/x.ab"),
        ("p/.a", "p/.a"),
        ("p/myrules", "p/myrules"),
    ] {
        assert_eq!(treated_by(&kinds, Path::new(path)), Path::new(by), "{path}");
    }
}
