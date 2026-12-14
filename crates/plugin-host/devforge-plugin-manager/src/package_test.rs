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

const MANIFEST: &str = "schema = 1\n[plugin]\nid = \"org.devlive.devforge.echo\"\nname = \"plugin.echo.name\"\nversion = \"1.2.0\"\nruntime = \"process\"\nentry = \"bin/echo\"\n";

fn sample() -> PackageBuilder {
    let mut builder = PackageBuilder::new();
    builder
        .file("plugin.toml", MANIFEST)
        .expect("manifest")
        .executable("bin/echo", "#!/bin/sh\n")
        .expect("bin");
    builder
}

fn written(builder: &PackageBuilder) -> Vec<u8> {
    builder
        .write(Cursor::new(Vec::new()))
        .expect("write")
        .into_inner()
}

#[test]
fn reads_a_package_back() {
    let mut original = sample();
    original
        .file(super::AUTHOR_SIGNATURE, "sig")
        .expect("signature");
    let bytes = written(&original);
    let read =
        PackageBuilder::read(Cursor::new(bytes), &super::PackageLimits::default()).expect("read");
    assert_eq!(read.digests(), original.digests());
    assert_eq!(read.get(super::AUTHOR_SIGNATURE), Some(&b"sig"[..]));
    assert_eq!(read.get(DIGESTS_FILE), None);
    assert_eq!(
        read.paths().collect::<Vec<_>>(),
        ["META-INF/author.sig", "bin/echo", "plugin.toml"]
    );
    let manifest = read.manifest().expect("manifest");
    assert_eq!(manifest.id().as_str(), "org.devlive.devforge.echo");
    // Executable bits survive a round trip.
    let again = written(&read);
    let mut zip = zip::ZipArchive::new(Cursor::new(again)).expect("zip");
    let binary = zip.by_name("bin/echo").expect("bin");
    // Marked as made on Unix on every machine, so the modes are read back everywhere.
    assert_eq!(binary.system(), zip::System::Unix);
    assert_eq!(binary.unix_mode().map(|m| m & 0o777), Some(0o755));
}

#[test]
fn refuses_to_read_an_altered_package() {
    // Hand-made zip whose digest list does not match plugin.toml.
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("plugin.toml", options).expect("start");
    std::io::Write::write_all(&mut zip, MANIFEST.as_bytes()).expect("write");
    zip.start_file(DIGESTS_FILE, options).expect("start");
    let listing = format!("{}  plugin.toml\n", "0".repeat(64));
    std::io::Write::write_all(&mut zip, listing.as_bytes()).expect("write");
    let bytes = zip.finish().expect("finish").into_inner();
    let error = PackageBuilder::read(Cursor::new(bytes), &super::PackageLimits::default())
        .expect_err("altered");
    assert_eq!(error.code(), "plugin.package.digest-mismatch");
}

#[test]
fn checks_the_manifest_and_its_files() {
    let mut missing = PackageBuilder::new();
    missing.file("plugin.toml", MANIFEST).expect("manifest");
    let error = missing.manifest().expect_err("entry missing");
    assert_eq!(error.code(), "plugin.manifest.invalid");
    assert_eq!(
        PackageBuilder::new().manifest().expect_err("none").code(),
        "plugin.package.manifest-missing"
    );
    let mut sample = sample();
    sample.remove("bin/echo");
    assert!(sample.manifest().is_err());
}
