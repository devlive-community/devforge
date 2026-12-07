use std::collections::BTreeMap;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

use devforge_plugin_manifest::Permissions;
use devforge_plugin_resolver::Environment;
use semver::Version;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::{Staging, Target, added_permissions};
use crate::{PackageBuilder, PackageLimits};

const MANIFEST: &str = r#"
schema = 1
[plugin]
id = "org.devlive.devforge.echo"
name = "plugin.echo.name"
version = "1.2.0"
runtime = "process"
entry = "bin/echo"
[compatibility]
platform = "^1.0"
os = ["macos", "linux", "windows"]
"#;

fn target() -> Target {
    Target::current(Environment {
        platform: Version::new(1, 4, 0),
        api: BTreeMap::new(),
    })
}

fn builder(manifest: &str) -> PackageBuilder {
    let mut builder = PackageBuilder::new();
    builder
        .file("plugin.toml", manifest)
        .expect("manifest")
        .executable("bin/echo", "#!/bin/sh\necho hi\n")
        .expect("bin")
        .file("locales/en.json", "{}")
        .expect("locale");
    builder
}

fn write(dir: &Path, name: &str, builder: &PackageBuilder) -> PathBuf {
    let path = dir.join(name);
    builder
        .write(File::create(&path).expect("create"))
        .expect("write");
    path
}

/// A zip written by hand, for packages the builder refuses to produce.
fn raw(dir: &Path, name: &str, files: &[(&str, &[u8])]) -> PathBuf {
    let path = dir.join(name);
    let mut zip = ZipWriter::new(File::create(&path).expect("create"));
    for (file, bytes) in files {
        zip.start_file(*file, SimpleFileOptions::default())
            .expect("start");
        zip.write_all(bytes).expect("write");
    }
    zip.finish().expect("finish");
    path
}

#[test]
fn stages_a_verified_package() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut builder = builder(MANIFEST);
    builder.file("META-INF/author.sig", "sig").expect("sig");
    let package = write(dir.path(), "echo.dfp", &builder);
    let staging = Staging::new(dir.path().join("staging"));

    let staged = staging.stage(&package, &target()).expect("stage");
    assert_eq!(staged.manifest.id().as_str(), "org.devlive.devforge.echo");
    assert_eq!(
        staged.dir,
        dir.path().join("staging/org.devlive.devforge.echo@1.2.0")
    );
    assert_eq!(
        std::fs::read_to_string(staged.dir.join("bin/echo")).expect("bin"),
        "#!/bin/sh\necho hi\n"
    );
    assert_eq!(staged.digests, builder.digests().into_bytes());
    assert_eq!(staged.digest.len(), 64);
    assert_eq!(staged.author_signature.as_deref(), Some(&b"sig"[..]));
    assert_eq!(staged.marketplace_signature, None);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &str| {
            std::fs::metadata(staged.dir.join(p))
                .expect("meta")
                .permissions()
                .mode()
                & 0o777
        };
        assert_eq!(mode("bin/echo"), 0o755);
        assert_eq!(mode("locales/en.json"), 0o644);
    }

    // Staging the same version again replaces it.
    let again = staging.stage(&package, &target()).expect("restage");
    assert_eq!(again.dir, staged.dir);
    staging.discard(&again).expect("discard");
    assert!(!staged.dir.exists());
    assert_eq!(std::fs::read_dir(staging.root()).expect("list").count(), 0);
}

fn stage_error(dir: &Path, package: &Path) -> String {
    let staging = Staging::new(dir.join("staging"));
    let error = staging.stage(package, &target()).expect_err("refused");
    // Nothing is left behind.
    assert_eq!(
        std::fs::read_dir(staging.root()).map_or(0, |l| l.count()),
        0,
        "{error}"
    );
    error.code().to_string()
}

#[test]
fn refuses_tampered_packages() {
    let dir = tempfile::tempdir().expect("tempdir");
    let d = dir.path();
    let builder = builder(MANIFEST);
    let digests = builder.digests();
    let manifest = MANIFEST.as_bytes();
    let bin: &[u8] = b"#!/bin/sh\necho hi\n";
    let tampered: &[u8] = b"#!/bin/sh\nrm -rf ~\n";
    let locale: &[u8] = b"{}";

    let case = |name: &str, files: &[(&str, &[u8])]| stage_error(d, &raw(d, name, files));
    assert_eq!(
        case(
            "no-digests.dfp",
            &[("plugin.toml", manifest), ("bin/echo", bin)]
        ),
        "plugin.package.digests-missing"
    );
    assert_eq!(
        case(
            "changed.dfp",
            &[
                ("plugin.toml", manifest),
                ("bin/echo", tampered),
                ("locales/en.json", locale),
                ("META-INF/MANIFEST.sha256", digests.as_bytes()),
            ]
        ),
        "plugin.package.digest-mismatch"
    );
    assert_eq!(
        case(
            "missing.dfp",
            &[
                ("plugin.toml", manifest),
                ("bin/echo", bin),
                ("META-INF/MANIFEST.sha256", digests.as_bytes()),
            ]
        ),
        "plugin.package.file-missing"
    );
    assert_eq!(
        case(
            "extra.dfp",
            &[
                ("plugin.toml", manifest),
                ("bin/echo", bin),
                ("locales/en.json", locale),
                ("bin/extra", bin),
                ("META-INF/MANIFEST.sha256", digests.as_bytes()),
            ]
        ),
        "plugin.package.file-unlisted"
    );
    assert_eq!(
        case("slip.dfp", &[("../outside", bin)]),
        "plugin.package.path-invalid"
    );
    assert!(!d.join("outside").exists());
    assert_eq!(
        case("case.dfp", &[("Readme", bin), ("README", bin)]),
        "plugin.package.path-duplicate"
    );
    std::fs::write(d.join("garbage.dfp"), b"not a zip").expect("write");
    assert_eq!(
        stage_error(d, &d.join("garbage.dfp")),
        "plugin.package.unreadable"
    );
}

#[test]
fn refuses_symlinks() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("link.dfp");
    let mut zip = ZipWriter::new(File::create(&path).expect("create"));
    zip.add_symlink("plugin.toml", "/etc/passwd", SimpleFileOptions::default())
        .expect("symlink");
    zip.finish().expect("finish");
    assert_eq!(stage_error(dir.path(), &path), "plugin.package.symlink");
}

#[test]
fn checks_the_manifest_and_the_target() {
    let dir = tempfile::tempdir().expect("tempdir");
    let d = dir.path();
    let broken = MANIFEST.replace("entry = \"bin/echo\"", "entry = \"bin/missing\"");
    assert_eq!(
        stage_error(d, &write(d, "broken.dfp", &builder(&broken))),
        "plugin.manifest.invalid"
    );
    let future = MANIFEST.replace("platform = \"^1.0\"", "platform = \"^2.0\"");
    assert_eq!(
        stage_error(d, &write(d, "future.dfp", &builder(&future))),
        "plugin.package.incompatible"
    );
    let other_arch = if std::env::consts::ARCH == "aarch64" {
        "x86_64"
    } else {
        "aarch64"
    };
    let elsewhere = MANIFEST.replace(
        "os = [\"macos\", \"linux\", \"windows\"]",
        &format!("arch = [\"{other_arch}\"]"),
    );
    assert_eq!(
        stage_error(d, &write(d, "arch.dfp", &builder(&elsewhere))),
        "plugin.package.incompatible"
    );
    let api = MANIFEST.replace(
        "platform = \"^1.0\"\n",
        "platform = \"^1.0\"\napi = { \"devforge:platform\" = \"^1.0\" }\n",
    );
    assert_eq!(
        stage_error(d, &write(d, "api.dfp", &builder(&api))),
        "plugin.package.incompatible"
    );
}

#[test]
fn enforces_size_limits() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut big = builder(MANIFEST);
    big.file("data.bin", vec![7_u8; 4096]).expect("data");
    let package = write(dir.path(), "big.dfp", &big);
    let staging = Staging::with_limits(
        dir.path().join("staging"),
        PackageLimits {
            max_file_bytes: 1024,
            ..PackageLimits::default()
        },
    );
    assert_eq!(
        staging.stage(&package, &target()).expect_err("big").code(),
        "plugin.package.too-large"
    );
    let few = Staging::with_limits(
        dir.path().join("staging2"),
        PackageLimits {
            max_files: 2,
            ..PackageLimits::default()
        },
    );
    assert_eq!(
        few.stage(&package, &target()).expect_err("many").code(),
        "plugin.package.too-many-files"
    );
}

#[test]
fn cleans_leftovers_and_reports_added_permissions() {
    let dir = tempfile::tempdir().expect("tempdir");
    let staging = Staging::new(dir.path().to_path_buf());
    std::fs::create_dir_all(dir.path().join(".tmp-1-0/x")).expect("mkdir");
    std::fs::create_dir_all(dir.path().join("org.devlive.devforge.a@1.0.0")).expect("mkdir");
    assert_eq!(staging.clean_temporaries().expect("clean"), 1);
    assert!(dir.path().join("org.devlive.devforge.a@1.0.0").exists());

    let old = Permissions {
        fs: vec!["project:r".into()],
        network: vec!["repo.maven.apache.org".into()],
        ..Permissions::default()
    };
    let new = Permissions {
        fs: vec!["project:rw".into()],
        network: vec!["repo.maven.apache.org".into()],
        secrets: vec!["own".into()],
        ..Permissions::default()
    };
    let added = added_permissions(&old, &new);
    assert_eq!(added.fs, ["project:rw"]);
    assert!(added.network.is_empty());
    assert_eq!(added.secrets, ["own"]);
    assert!(added_permissions(&new, &new).is_empty());
}
