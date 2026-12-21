use std::fs;
use std::path::{Path, PathBuf};

use semver::Version;

use super::{Applied, Installation, apply, stage};
use crate::release::{Channel, Format, Release};

fn release(format: Format, file: &str) -> Release {
    Release {
        path: format!("app/x/1.1.0/{file}"),
        length: 0,
        version: Version::new(1, 1, 0),
        channel: Channel::Stable,
        format,
        notes: Default::default(),
    }
}

/// A gzipped tar of a small `DevForge.app` whose executable prints `version`.
fn bundle(version: &str) -> Vec<u8> {
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::fast(),
    ));
    let mut add = |path: &str, bytes: &[u8], mode: u32| {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(mode);
        header.set_cksum();
        builder
            .append_data(&mut header, path, bytes)
            .expect("append");
    };
    add("DevForge.app/Contents/Info.plist", b"<plist/>", 0o644);
    add(
        "DevForge.app/Contents/MacOS/devforge",
        version.as_bytes(),
        0o755,
    );
    builder.into_inner().expect("tar").finish().expect("gzip")
}

#[test]
fn detects_how_the_application_is_installed() {
    let exe = Path::new("/Applications/DevForge.app/Contents/MacOS/devforge");
    assert_eq!(
        Installation::detect("macos", exe, None),
        Installation::MacApp(PathBuf::from("/Applications/DevForge.app"))
    );
    assert_eq!(
        Installation::detect("macos", Path::new("/usr/local/bin/devforge"), None),
        Installation::Unmanaged
    );
    assert_eq!(
        Installation::detect(
            "macos",
            Path::new("/src/devforge/target/debug/devforge"),
            None
        ),
        Installation::Unmanaged,
        "a build folder is not updated"
    );
    assert_eq!(
        Installation::detect(
            "linux",
            Path::new("/tmp/.mount/devforge"),
            Some(std::env::temp_dir().join("DevForge.AppImage"))
        ),
        Installation::AppImage(std::env::temp_dir().join("DevForge.AppImage"))
    );
    assert_eq!(
        Installation::detect("linux", Path::new("/usr/bin/devforge"), None),
        Installation::Unmanaged
    );
    let windows = Installation::detect(
        "windows",
        Path::new("C:/Program Files/DevForge/devforge.exe"),
        None,
    );
    assert_eq!(windows.format(), Some(Format::WindowsInstaller));
    assert_eq!(Installation::Unmanaged.format(), None);
}

#[test]
fn replaces_an_application_bundle() {
    let root = tempfile::tempdir().expect("root");
    let installed = root.path().join("Applications").join("DevForge.app");
    let staging = root.path().join("cache");
    // The installed version, its executable saying "1.0.0".
    let old = stage(
        &release(Format::MacApp, "DevForge.app.tar.gz"),
        &bundle("1.0.0"),
        &root.path().join("old"),
    )
    .expect("old");
    fs::create_dir_all(installed.parent().expect("parent")).expect("dir");
    fs::rename(old, &installed).expect("install");

    let staged = stage(
        &release(Format::MacApp, "DevForge.app.tar.gz"),
        &bundle("1.1.0"),
        &staging,
    )
    .expect("stage");
    assert_eq!(staged, staging.join("1.1.0").join("DevForge.app"));
    let applied = apply(&Installation::MacApp(installed.clone()), &staged).expect("apply");
    assert_eq!(applied, Applied::Restart);
    let exe = installed.join("Contents/MacOS/devforge");
    assert_eq!(fs::read(&exe).expect("exe"), b"1.1.0");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&exe).expect("meta").permissions().mode();
        assert_eq!(mode & 0o111, 0o111, "still executable");
    }
    assert!(!root.path().join("Applications/DevForge.app.old").exists());
    assert!(!root.path().join("Applications/DevForge.app.new").exists());
}

#[test]
fn refuses_an_archive_without_one_bundle() {
    let dir = tempfile::tempdir().expect("dir");
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::fast(),
    ));
    let mut header = tar::Header::new_gnu();
    header.set_size(1);
    header.set_mode(0o644);
    header.set_cksum();
    builder
        .append_data(&mut header, "readme.txt", &b"x"[..])
        .expect("append");
    let bytes = builder.into_inner().expect("tar").finish().expect("gzip");
    let error =
        stage(&release(Format::MacApp, "x.tar.gz"), &bytes, dir.path()).expect_err("no app");
    assert_eq!(error.code(), "update.archive-invalid");
    let error = stage(
        &release(Format::MacApp, "x.tar.gz"),
        b"not gzip",
        dir.path(),
    )
    .expect_err("garbage");
    assert_eq!(error.code(), "update.archive-invalid");
}

#[test]
fn replaces_an_app_image() {
    let dir = tempfile::tempdir().expect("dir");
    let image = dir.path().join("DevForge.AppImage");
    fs::write(&image, b"old").expect("old");
    let staged = stage(
        &release(Format::AppImage, "DevForge.AppImage"),
        b"new",
        &dir.path().join("cache"),
    )
    .expect("stage");
    assert_eq!(
        apply(&Installation::AppImage(image.clone()), &staged).expect("apply"),
        Applied::Restart
    );
    assert_eq!(fs::read(&image).expect("image"), b"new");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&image).expect("meta").permissions().mode() & 0o777,
            0o755
        );
    }
    assert_eq!(
        apply(&Installation::Unmanaged, &staged)
            .expect_err("unmanaged")
            .code(),
        "update.unsupported"
    );
}
