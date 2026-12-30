use std::io::Write;

use super::*;

fn package(entry: &str) -> Package {
    Package {
        name: "toy".into(),
        version: "1.2".into(),
        entry: entry.into(),
        ..Package::default()
    }
}

#[test]
fn an_archive_is_unpacked_without_the_folder_around_all_of_it() {
    let dir = tempfile::tempdir().expect("dir");
    // Called anything: what is in it counts.
    let file = dir.path().join("toy.sit");
    let mut zip = zip::ZipWriter::new(fs::File::create(&file).expect("create"));
    let options = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
    zip.start_file("toy-1.2/bin/toy", options).expect("file");
    zip.write_all(b"#!").expect("write");
    zip.start_file("toy-1.2/README", options).expect("file");
    zip.finish().expect("finish");

    let data = dir.path().join("data");
    assert_eq!(Package::here(&data, "toy", "bin/toy"), None);
    let entry = package("bin/toy").unpack(&file, &data).expect("unpacked");
    assert_eq!(entry, data.join("toy/1.2/bin/toy"));
    assert_eq!(Package::here(&data, "toy", "bin/toy"), Some(entry));
    assert!(!data.join("toy/1.2.part").exists());

    let error = package("bin/other")
        .unpack(&file, &data)
        .expect_err("other");
    assert_eq!(error.code(), "download.archive-invalid");
    assert!(data.join("toy/1.2/bin/toy").is_file(), "the old one stays");
}

#[test]
fn a_plain_file_is_kept_as_its_entry() {
    let dir = tempfile::tempdir().expect("dir");
    let file = dir.path().join("toy.phar");
    fs::write(&file, "<?php").expect("write");
    let entry = package("toy.phar").unpack(&file, dir.path()).expect("kept");
    assert_eq!(fs::read_to_string(entry).expect("read"), "<?php");
}

#[test]
fn the_last_release_is_the_first_in_the_feed() {
    let feed = "<feed><id>tag:github.com,2008:https://github.com/o/r/releases</id>\
                <entry><id>tag:github.com,2008:Repository/97/r/v2.1</id></entry>\
                <entry><id>tag:github.com,2008:Repository/97/r/v2.0</id></entry></feed>";
    assert_eq!(first_tag(feed).as_deref(), Some("r/v2.1"));
    assert_eq!(first_tag("<html></html>"), None);
}
