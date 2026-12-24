use std::io::Write;

use super::*;

#[test]
fn every_system_has_its_package() {
    let mac = Package::of("macos", "aarch64").expect("package");
    assert_eq!(
        mac.url(),
        "https://registry.npmjs.org/@typescript/typescript-darwin-arm64/-/typescript-darwin-arm64-7.0.2.tgz"
    );
    assert_eq!(mac.folder(), "typescript/7.0.2-darwin-arm64");
    for (os, arch, platform) in [
        ("macos", "x86_64", "darwin-x64"),
        ("linux", "x86_64", "linux-x64"),
        ("linux", "aarch64", "linux-arm64"),
        ("windows", "x86_64", "win32-x64"),
        ("windows", "aarch64", "win32-arm64"),
    ] {
        let package = Package::of(os, arch).expect("package");
        assert_eq!(package.platform, platform);
        assert_eq!(package.sha512.len(), 128);
    }
    let error = Package::of("freebsd", "riscv64").expect_err("none");
    assert_eq!(error.code(), "javascript.platform-unsupported");
}

/// A package with `files` at `path`.
fn package(path: &Path, files: &[(&str, &str)]) {
    let out = fs::File::create(path).expect("file");
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
        out,
        flate2::Compression::fast(),
    ));
    for (name, text) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(text.len() as u64);
        header.set_mode(0o644);
        // Written as it is: the builder refuses the names a bad package would have.
        let bytes = name.as_bytes();
        header.as_gnu_mut().expect("gnu").name[..bytes.len()].copy_from_slice(bytes);
        header.set_cksum();
        tar.append(&header, text.as_bytes()).expect("entry");
    }
    tar.into_inner()
        .and_then(flate2::write::GzEncoder::finish)
        .and_then(|mut file| file.flush())
        .expect("written");
}

#[test]
fn a_package_is_unpacked_whole_or_not_at_all() {
    let temp = tempfile::tempdir().expect("temp");
    let file = temp.path().join("a.tgz");
    let folder = temp.path().join("typescript/7");
    let name = if cfg!(windows) {
        "package/lib/tsc.exe"
    } else {
        "package/lib/tsc"
    };
    package(
        &file,
        &[(name, "program"), ("package/lib/lib.d.ts", "types")],
    );
    unpack(&file, &folder).expect("unpacked");
    // Again over what is there.
    unpack(&file, &folder).expect("unpacked again");
    assert_eq!(
        fs::read_to_string(program(&folder)).expect("program"),
        "program"
    );
    assert!(folder.join("lib/lib.d.ts").is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(program(&folder))
            .expect("meta")
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111);
    }

    for files in [
        &[("package/lib/other", "x")][..],
        &[(name, "x"), ("package/../../out", "x")][..],
    ] {
        let other = temp.path().join("typescript/8");
        package(&file, files);
        let error = unpack(&file, &other).expect_err("refused");
        assert_eq!(error.code(), "javascript.server-broken");
        assert!(!other.exists());
    }
    assert!(!temp.path().join("out").exists());
}
