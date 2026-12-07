use std::collections::BTreeMap;
use std::io::Cursor;

use super::{DIGESTS_FILE, PackageBuilder, check_path, parse_digests, render_digests};

#[test]
fn checks_paths() {
    for good in ["plugin.toml", "bin/x86_64-apple-darwin/echo", "a.b/c-d_e"] {
        check_path(good).expect(good);
    }
    for bad in [
        "", "/abs", "a//b", "a/./b", "../x", "a/..", "a\\b", "C:/x", "dir/", "nul\0",
    ] {
        assert_eq!(
            check_path(bad).expect_err(bad).code(),
            "plugin.package.path-invalid"
        );
    }
}

#[test]
fn digest_lists_round_trip_and_stay_strict() {
    let digests = BTreeMap::from([
        ("a.txt".to_string(), "0".repeat(64)),
        ("b/c.txt".to_string(), "f".repeat(64)),
    ]);
    let text = render_digests(&digests);
    assert_eq!(
        text,
        format!("{}  a.txt\n{}  b/c.txt\n", "0".repeat(64), "f".repeat(64))
    );
    assert_eq!(parse_digests(&text).expect("parse"), digests);
    assert!(parse_digests("").expect("empty").is_empty());

    let zero = "0".repeat(64);
    for bad in [
        format!("{zero}  a.txt"),               // no final newline
        format!("{zero} a.txt\n"),              // one space
        format!("{}  a.txt\n", "0".repeat(63)), // short digest
        format!("{}  a.txt\n", "A".repeat(64)), // uppercase
        format!("{zero}  b\n{zero}  a\n"),      // unsorted
        format!("{zero}  a\n{zero}  a\n"),      // duplicate
        format!("{zero}  ../a\n"),              // bad path
    ] {
        assert_eq!(
            parse_digests(&bad).expect_err(&bad).code(),
            "plugin.package.digests-malformed",
            "{bad:?}"
        );
    }
}

#[test]
fn builds_packages_with_a_digest_list() {
    let mut builder = PackageBuilder::new();
    builder
        .file("plugin.toml", "x")
        .expect("add")
        .file("META-INF/author.sig", "sig")
        .expect("add");
    assert!(builder.file(DIGESTS_FILE, "forged").is_err());
    assert!(builder.file("../evil", "x").is_err());

    let digests = builder.digests();
    // Signatures are not listed: they sign the list.
    assert_eq!(digests.lines().count(), 1);
    assert!(digests.ends_with("  plugin.toml\n"));

    let bytes = builder
        .write(Cursor::new(Vec::new()))
        .expect("write")
        .into_inner();
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("zip");
    let mut names: Vec<String> = (0..zip.len())
        .map(|i| {
            zip.by_index(i)
                .expect("entry")
                .name()
                .expect("name")
                .to_string()
        })
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "META-INF/MANIFEST.sha256",
            "META-INF/author.sig",
            "plugin.toml"
        ]
    );
}
