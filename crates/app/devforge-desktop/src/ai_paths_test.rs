use std::path::Path;

use devforge_ai::Ignore;

use super::*;

fn inside(path: &str) -> Place {
    Place::Inside(path.into())
}

#[test]
fn files_there_and_not_there_yet_are_placed_in_the_project() {
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    std::fs::create_dir_all(root.join("src")).expect("dir");
    std::fs::write(root.join("src/a.rs"), "a").expect("a");
    assert_eq!(place(root, &root.join("src/a.rs")), inside("src/a.rs"));
    assert_eq!(
        place(root, &root.join("src/new/b.rs")),
        inside("src/new/b.rs")
    );
    assert_eq!(place(root, root), inside(""));
    let gone = Path::new("/no/such/project");
    assert_eq!(place(gone, &gone.join("a/b.rs")), inside("a/b.rs"));
}

#[test]
fn names_without_case_do_not_get_around_the_rules() {
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    std::fs::write(root.join(".env"), "KEY=1").expect("env");
    // Where names have case, `.ENV` is another file, which is not there.
    let same = root.join(".ENV").exists();
    assert_eq!(kept_home(&Ignore::default(), root, ".ENV"), same);
}

#[cfg(unix)]
#[test]
fn links_are_followed() {
    use std::os::unix::fs::symlink;

    let (temp, other) = (
        tempfile::tempdir().expect("temp"),
        tempfile::tempdir().expect("other"),
    );
    let (root, elsewhere) = (temp.path(), other.path());
    std::fs::create_dir_all(root.join("secrets")).expect("dir");
    std::fs::write(root.join("secrets/key"), "k").expect("key");
    std::fs::write(root.join("a.txt"), "a").expect("a");
    std::fs::write(elsewhere.join("id_rsa"), "k").expect("rsa");
    std::fs::write(elsewhere.join("notes.txt"), "n").expect("notes");
    symlink("a.txt", root.join("same.txt")).expect("link");
    symlink("secrets", root.join("open")).expect("link");
    symlink(elsewhere, root.join("out")).expect("link");
    symlink(elsewhere.join("nothing"), root.join("dangling")).expect("link");

    assert_eq!(place(root, &root.join("same.txt")), inside("a.txt"));
    assert_eq!(place(root, &root.join("open/new")), inside("secrets/new"));
    for path in ["out", "out/notes.txt", "out/new.txt", "dangling"] {
        assert!(
            matches!(place(root, &root.join(path)), Place::Outside(_)),
            "{path}"
        );
    }

    let ignore = Ignore::default();
    assert!(kept_home(&ignore, root, "open/key"));
    assert!(kept_home(&ignore, root, "out/id_rsa"));
    assert!(!kept_home(&ignore, root, "same.txt"));
    assert!(!kept_home(&ignore, root, "out/notes.txt"));
}
