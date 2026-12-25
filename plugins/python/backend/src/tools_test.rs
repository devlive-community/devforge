use std::io::Write;

use super::*;

fn tgz(files: &[(&str, &str)]) -> Vec<u8> {
    let mut archive = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::fast(),
    ));
    for (path, text) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(text.len() as u64);
        header.set_mode(0o644);
        archive
            .append_data(&mut header, path, text.as_bytes())
            .expect("entry");
    }
    archive.into_inner().expect("tar").finish().expect("gz")
}

fn wheel(files: &[(&str, &str)]) -> Vec<u8> {
    let mut archive = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    for (path, text) in files {
        archive
            .start_file(*path, zip::write::SimpleFileOptions::default())
            .expect("entry");
        archive.write_all(text.as_bytes()).expect("text");
    }
    archive.finish().expect("zip").into_inner()
}

#[test]
fn packages_are_unpacked_whole_or_not_at_all() {
    let dir = tempfile::tempdir().expect("dir");
    let data = dir.path();
    let file = data.join("package");
    let good = [
        (
            PYRIGHT,
            tgz(&[(PYRIGHT.entry, "a"), ("package/dist/b.js", "b")]),
        ),
        (
            DEBUGPY,
            wheel(&[(DEBUGPY.entry, "a"), ("debugpy/adapter/b.py", "b")]),
        ),
    ];
    for (package, bytes) in good {
        assert_eq!(package.installed(data), None);
        fs::write(&file, bytes).expect("write");
        package.unpack(&file, data).expect("unpack");
        assert!(package.installed(data).is_some());
        // Again, over what is there.
        package.unpack(&file, data).expect("unpack");
    }
    let bad = [
        (PYRIGHT, tgz(&[("package/other.js", "a")])),
        (DEBUGPY, wheel(&[(DEBUGPY.entry, "a"), ("../out.py", "b")])),
        (DEBUGPY, b"no archive".to_vec()),
    ];
    for (package, bytes) in bad {
        fs::write(&file, bytes).expect("write");
        let error = package.unpack(&file, data).expect_err("broken");
        assert_eq!(error.code(), "python.download-broken");
        assert!(package.installed(data).is_some());
    }
    assert!(!data.join("debugpy/out.py").exists());
}
