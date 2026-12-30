use super::*;
use serde_json::json;

#[test]
fn the_archive_for_the_system_is_taken() {
    let one = json!({ "version": "go1.28rc1", "files": [
        { "filename": "go1.28rc1.darwin-arm64.pkg", "os": "darwin", "arch": "arm64",
          "sha256": "aa", "size": 1, "kind": "installer" },
        { "filename": "go1.28rc1.darwin-arm64.tar.gz", "os": "darwin", "arch": "arm64",
          "sha256": "bb", "size": 2, "kind": "archive" },
    ] });
    let found = release(&one, ("darwin", "arm64")).expect("release");
    assert_eq!(found.version, "1.28-rc1");
    assert_eq!(found.url, "https://go.dev/dl/go1.28rc1.darwin-arm64.tar.gz");
    assert_eq!((found.sum, found.size), (Sum::Sha256("bb".into()), Some(2)));
    assert_eq!(release(&one, ("linux", "amd64")), None);
}
