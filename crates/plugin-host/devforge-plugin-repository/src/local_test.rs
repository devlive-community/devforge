use std::fs;

use super::LocalTransport;
use crate::client::Transport;

#[test]
fn reads_files_inside_the_repository_only() {
    let dir = tempfile::tempdir().expect("temp");
    fs::create_dir_all(dir.path().join("targets/a")).expect("dir");
    fs::write(dir.path().join("targets/a/x.dfp"), b"12345").expect("write");
    let transport = LocalTransport::new(dir.path().to_path_buf());
    assert_eq!(
        transport.fetch("targets/a/x.dfp", 5).expect("read"),
        Some(b"12345".to_vec())
    );
    assert_eq!(
        transport.fetch("targets/a/missing", 5).expect("missing"),
        None
    );
    let error = transport.fetch("targets/a/x.dfp", 4).expect_err("large");
    assert_eq!(error.code(), "repository.too-large");
    for path in ["../secret", "/etc/passwd", "targets//x", "a\\b", ""] {
        let error = transport.fetch(path, 10).expect_err(path);
        assert_eq!(error.code(), "repository.path.invalid", "{path}");
    }
}
