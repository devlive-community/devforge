use std::fs;
use std::path::Path;

use super::RepositoryPlugin;

fn touch(path: &Path) {
    fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    fs::write(path, "").expect("file");
}

#[test]
fn the_index_is_kept_and_built_again_when_asked() {
    let dir = tempfile::tempdir().expect("dir");
    let home = dir.path().join("home");
    let data = dir.path().join("data");
    touch(&home.join(".m2/repository/a/b/1/b-1.jar"));
    let plugin = RepositoryPlugin::with_dirs(Some(home.clone()), Some(data.clone()));
    assert_eq!(plugin.index(false).expect("index").artifacts.len(), 1);
    assert!(data.join("index.json").is_file(), "kept");

    touch(&home.join(".m2/repository/a/c/1/c-1.jar"));
    assert_eq!(
        plugin.index(false).expect("cached").artifacts.len(),
        1,
        "fresh enough"
    );
    let fresh = RepositoryPlugin::with_dirs(Some(home), Some(data));
    assert_eq!(
        fresh.index(false).expect("loaded").artifacts.len(),
        1,
        "read back"
    );
    assert_eq!(fresh.index(true).expect("again").artifacts.len(), 2);

    let lost = RepositoryPlugin::with_dirs(None, None);
    assert_eq!(
        lost.index(false).expect_err("no home").code(),
        "jvm-repository.no-home"
    );
}
