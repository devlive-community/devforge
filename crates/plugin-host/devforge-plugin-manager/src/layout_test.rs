use std::path::Path;

use crate::PluginDirs;

const NAME: &str = "org.devlive.devforge.maven";

#[test]
fn resolves_staged_paths() {
    let dir = tempfile::tempdir().expect("tempdir");
    let dirs = PluginDirs::under(dir.path());
    let inside = dirs.staging().join(format!("{NAME}@1.0.0"));
    assert_eq!(
        dirs.resolve_staged(Path::new(&format!("staging/{NAME}@1.0.0")))
            .expect("relative"),
        inside
    );
    assert_eq!(dirs.resolve_staged(&inside).expect("absolute"), inside);
    for bad in ["staging", "staging/a/b", "other/x", "/tmp/x"] {
        assert!(dirs.resolve_staged(Path::new(bad)).is_err(), "{bad}");
    }
}
