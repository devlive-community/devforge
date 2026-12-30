use std::path::{Path, PathBuf};

use super::{file_path, file_uri, location_path, opaque_uri};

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

#[test]
fn places_of_other_schemes_keep_their_uri_and_show_a_name() {
    let uri = "jdt://contents/rt.jar/java.util/LinkedHashMap.class?=demo/%5C/jdk%5C/rt.jar%3Cjava.util(LinkedHashMap.class";
    let path = location_path(uri).expect("a path");
    assert!(path.starts_with("jdt:///jdt%3A%2F%2Fcontents"));
    assert!(path.ends_with("/LinkedHashMap.java"), "{path}");
    assert_eq!(path.matches('/').count(), 4, "the URI is one segment");
    assert_eq!(opaque_uri(&path).as_deref(), Some(uri));
    assert_eq!(location_path("file:///p/a.rs").as_deref(), Some("/p/a.rs"));
    assert_eq!(location_path("no uri"), None);
    assert_eq!(location_path("1x://a"), None);
}

#[test]
fn files_in_archives_are_kept_apart_from_the_paths_the_ide_reads() {
    let uri = "jar:///home/me/My%20Libs/a.jar!/org/Names.kt";
    let path = location_path(uri).expect("a path");
    assert!(path.starts_with("library:///jar%3A"), "{path}");
    assert!(path.ends_with("/Names.kt"), "{path}");
    assert_eq!(opaque_uri(&path).as_deref(), Some(uri));
    assert_eq!(
        super::decoded(uri).as_deref(),
        Some("jar:///home/me/My Libs/a.jar!/org/Names.kt")
    );
}
