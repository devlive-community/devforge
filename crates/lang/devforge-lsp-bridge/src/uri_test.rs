use std::path::{Path, PathBuf};

use super::{file_path, file_uri};

#[test]
fn paths_become_file_uris_and_back() {
    let path = Path::new("/home/me/My Project/数据/a#b.rs");
    let uri = file_uri(path);
    assert_eq!(
        uri,
        "file:///home/me/My%20Project/%E6%95%B0%E6%8D%AE/a%23b.rs"
    );
    assert_eq!(file_path(&uri), Some(path.to_path_buf()));
}

#[test]
fn windows_drives_are_written_as_servers_expect() {
    assert_eq!(
        file_uri(Path::new(r"C:\work\a.rs")),
        "file:///c%3A/work/a.rs"
    );
    assert_eq!(
        file_path("file:///c%3A/work/a.rs"),
        Some(PathBuf::from("C:/work/a.rs"))
    );
    assert_eq!(file_path("file:///D:/x"), Some(PathBuf::from("D:/x")));
}

#[test]
fn other_uris_have_no_path() {
    assert_eq!(
        file_path("jdt://contents/rt.jar/java.lang/String.class"),
        None
    );
    assert_eq!(file_path("file://server/share/a"), None);
    assert_eq!(file_path("file:///bad%zz"), None);
    assert_eq!(file_path("file://localhost/a"), Some(PathBuf::from("/a")));
}
