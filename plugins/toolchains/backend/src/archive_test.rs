use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

use super::{Format, unpack};

enum Item<'a> {
    File(&'a str, &'a [u8], u32),
    Dir(&'a str),
    Link(&'a str, &'a str),
}

fn tar_gz(path: &Path, items: &[Item<'_>]) {
    let file = File::create(path).expect("create");
    let gz = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
    let mut builder = tar::Builder::new(gz);
    for item in items {
        let mut header = tar::Header::new_gnu();
        match item {
            Item::File(name, data, mode) => {
                header.set_entry_type(tar::EntryType::Regular);
                header.set_size(data.len() as u64);
                header.set_mode(*mode);
                // Written raw so that paths the builder would refuse can be tested.
                header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
                header.set_cksum();
                builder.append(&header, *data).expect("file");
            }
            Item::Dir(name) => {
                header.set_entry_type(tar::EntryType::Directory);
                header.set_size(0);
                header.set_mode(0o755);
                header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
                header.set_cksum();
                builder.append(&header, &[][..]).expect("dir");
            }
            Item::Link(name, target) => {
                header.set_entry_type(tar::EntryType::Symlink);
                header.set_size(0);
                header.set_mode(0o777);
                header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
                header.as_old_mut().linkname[..target.len()].copy_from_slice(target.as_bytes());
                header.set_cksum();
                builder.append(&header, &[][..]).expect("link");
            }
        }
    }
    builder
        .into_inner()
        .expect("tar")
        .finish()
        .expect("gz")
        .flush()
        .expect("flush");
}

fn never() -> bool {
    false
}

#[test]
fn formats_come_from_the_file_name() {
    assert_eq!(Format::of("jdk.tar.gz").expect("tgz"), Format::TarGz);
    assert_eq!(Format::of("JDK.TGZ").expect("tgz"), Format::TarGz);
    assert_eq!(Format::of("jdk.zip").expect("zip"), Format::Zip);
    let error = Format::of("jdk.msi").expect_err("msi");
    assert_eq!(error.code(), "toolchain.archive-unsupported");
}

#[test]
fn a_tarball_unpacks_with_modes_and_inner_links() {
    let dir = tempfile::tempdir().expect("dir");
    let archive = dir.path().join("a.tar.gz");
    tar_gz(
        &archive,
        &[
            Item::Dir("jdk/"),
            Item::File("jdk/bin/java", b"#!", 0o755),
            Item::File("jdk/release", b"JAVA_VERSION=\"21\"", 0o644),
            Item::Link("jdk/legal/java.base/LICENSE", "../../release"),
        ],
    );
    let out = dir.path().join("out");
    unpack(&archive, Format::TarGz, &out, &never).expect("unpacked");
    assert_eq!(
        fs::read_to_string(out.join("jdk/legal/java.base/LICENSE")).expect("through link"),
        "JAVA_VERSION=\"21\""
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(out.join("jdk/bin/java"))
            .expect("java")
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111);
    }
}

#[test]
fn entries_leaving_the_folder_are_refused() {
    let mut cases: Vec<&[Item<'_>]> = vec![
        &[Item::File("../evil", b"x", 0o644)],
        &[Item::File("/tmp/evil", b"x", 0o644)],
        &[Item::Link("jdk/l", "../../evil")],
    ];
    // Through a link made inside: only where links are made (Windows makes none).
    if cfg!(unix) {
        cases.push(&[
            Item::Dir("a/"),
            Item::Link("a/s", ".."),
            Item::Link("a/s/l", "../x"),
        ]);
    }
    for (index, items) in cases.iter().enumerate() {
        let dir = tempfile::tempdir().expect("dir");
        let archive = dir.path().join("a.tar.gz");
        tar_gz(&archive, items);
        let error =
            unpack(&archive, Format::TarGz, &dir.path().join("out"), &never).expect_err("refused");
        assert_eq!(error.code(), "toolchain.archive-entry", "case {index}");
    }
}

#[test]
fn a_zip_unpacks_and_cancelling_stops_it() {
    let dir = tempfile::tempdir().expect("dir");
    let archive = dir.path().join("a.zip");
    {
        let mut zip = zip::ZipWriter::new(File::create(&archive).expect("create"));
        let options = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
        zip.add_directory("jdk/", options).expect("dir");
        zip.start_file("jdk/bin/java.exe", options).expect("file");
        zip.write_all(b"MZ").expect("write");
        zip.finish().expect("finish");
    }
    let out = dir.path().join("out");
    unpack(&archive, Format::Zip, &out, &never).expect("unpacked");
    assert_eq!(fs::read(out.join("jdk/bin/java.exe")).expect("exe"), b"MZ");
    let error =
        unpack(&archive, Format::Zip, &dir.path().join("again"), &|| true).expect_err("cancelled");
    assert_eq!(error.code(), "task.cancelled");
}
