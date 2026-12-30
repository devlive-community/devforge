use std::cell::RefCell;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use serde_json::{Value, json};

use super::{Digest, Resolved, Steps, checksum, folder_name, install};
use crate::model::{ToolchainKind, ToolchainSource};

const SHA: &str = "4062edaf750fb8074e7e83e0c9028c94e32468a8b6f1614774328ef045150f93";

/// A provider whose package is a tarball of a folder `jdk-21/Contents/Home/bin/java`.
struct Fake {
    work: PathBuf,
    resolved: Value,
    verify: Box<dyn Fn(&Path) -> Value>,
    cancel_at: Option<&'static str>,
    steps: RefCell<Vec<String>>,
}

impl Fake {
    fn new(work: &Path) -> Self {
        Self {
            work: work.to_path_buf(),
            resolved: json!({
                "url": "https://example.com/jdk-21.tar.gz",
                "filename": "jdk-21.tar.gz",
                "checksumType": "sha256",
                "checksum": SHA,
            }),
            verify: Box::new(|dir| {
                let home = dir.join("Contents/Home");
                json!({ "toolchain": {
                    "kind": "jdk", "vendor": "temurin", "version": "21.0.5+11", "arch": "aarch64",
                    "home": home, "source": { "type": "detected", "how": "download" },
                    "executables": { "java": home.join("bin/java") },
                }})
            }),
            cancel_at: None,
            steps: RefCell::new(Vec::new()),
        }
    }
}

impl Steps for Fake {
    fn resolve(&self) -> Result<Value> {
        Ok(self.resolved.clone())
    }

    fn fetch_text(&self, _url: &str) -> Result<String> {
        Ok(format!("{SHA}  jdk-21.tar.gz\n"))
    }

    fn download(
        &self,
        url: &str,
        path: &str,
        digest: &Digest,
        _size: Option<u64>,
    ) -> Result<PathBuf> {
        assert_eq!(url, "https://example.com/jdk-21.tar.gz");
        assert_eq!(path, "downloads/jdk-21.tar.gz");
        assert_eq!((digest.algorithm, digest.value.as_str()), ("sha256", SHA));
        let file = self.work.join("jdk-21.tar.gz");
        let gz = flate2::write::GzEncoder::new(
            File::create(&file).expect("create"),
            flate2::Compression::fast(),
        );
        let mut builder = tar::Builder::new(gz);
        let mut header = tar::Header::new_gnu();
        header.set_size(2);
        header.set_mode(0o755);
        builder
            .append_data(&mut header, "jdk-21/Contents/Home/bin/java", &b"#!"[..])
            .expect("append");
        builder
            .into_inner()
            .expect("tar")
            .finish()
            .expect("gz")
            .flush()
            .expect("flush");
        Ok(file)
    }

    fn verify(&self, dir: &Path) -> Result<Value> {
        Ok((self.verify)(dir))
    }

    fn step(&self, key: &str) {
        self.steps.borrow_mut().push(key.to_string());
    }

    fn cancelled(&self) -> bool {
        self.cancel_at
            .is_some_and(|at| self.steps.borrow().last().is_some_and(|s| s == at))
    }
}

fn jdk() -> ToolchainKind {
    ToolchainKind::new("jdk").expect("kind")
}

#[test]
fn a_package_is_installed_into_its_own_folder() {
    let work = tempfile::tempdir().expect("work");
    let root = tempfile::tempdir().expect("root");
    let fake = Fake::new(work.path());
    let toolchain = install(&fake, &jdk(), root.path(), None).expect("installed");
    let target = root.path().join("temurin-21.0.5+11-aarch64");
    assert_eq!(toolchain.home, target.join("Contents/Home"));
    assert_eq!(
        toolchain.executables["java"],
        target.join("Contents/Home/bin/java")
    );
    assert!(toolchain.home.join("bin/java").is_file());
    assert_eq!(
        toolchain.source,
        ToolchainSource::Downloaded {
            url: "https://example.com/jdk-21.tar.gz".into(),
            sha256: SHA.into(),
            sha512: None,
        }
    );
    let left: Vec<_> = std::fs::read_dir(root.path())
        .expect("root")
        .map(|e| e.expect("entry").file_name())
        .collect();
    assert_eq!(left, vec!["temurin-21.0.5+11-aarch64"]);
    assert!(
        !work.path().join("jdk-21.tar.gz").exists(),
        "archive removed"
    );
    assert_eq!(fake.steps.borrow().len(), 4);

    let again = install(&Fake::new(work.path()), &jdk(), root.path(), None).expect_err("exists");
    assert_eq!(again.code(), "toolchain.install-exists");
    assert_eq!(std::fs::read_dir(root.path()).expect("root").count(), 1);
}

#[test]
fn failures_leave_nothing_behind() {
    let work = tempfile::tempdir().expect("work");
    let root = tempfile::tempdir().expect("root");
    let mut outside = Fake::new(work.path());
    outside.verify = Box::new(|_| {
        json!({ "toolchain": {
            "kind": "jdk", "version": "21", "arch": "aarch64", "home": "/usr",
            "source": { "type": "manual" },
        }})
    });
    let error = install(&outside, &jdk(), root.path(), None).expect_err("home outside");
    assert_eq!(error.code(), "toolchain.verify-invalid");

    let mut cancelled = Fake::new(work.path());
    cancelled.cancel_at = Some(super::STEP_VERIFY);
    let error = install(&cancelled, &jdk(), root.path(), None).expect_err("cancelled");
    assert_eq!(error.code(), "task.cancelled");

    let mut wrong = Fake::new(work.path());
    wrong.verify = Box::new(|_| json!({ "nothing": true }));
    let error = install(&wrong, &jdk(), root.path(), None).expect_err("no toolchain");
    assert_eq!(error.code(), "toolchain.verify-invalid");

    assert_eq!(std::fs::read_dir(root.path()).expect("root").count(), 0);
    assert_eq!(std::fs::read_dir(work.path()).expect("work").count(), 0);
}

#[test]
fn unsafe_names_and_missing_checksums_stop_before_downloading() {
    let work = tempfile::tempdir().expect("work");
    for (resolved, code) in [
        (
            json!({ "url": "u", "filename": "../x.tar.gz", "checksum": SHA }),
            "toolchain.download-invalid",
        ),
        (
            json!({ "url": "u", "filename": "x.tar.gz" }),
            "toolchain.checksum-missing",
        ),
        (
            json!({ "url": "u", "filename": "x.pkg", "checksum": SHA }),
            "download.archive-unsupported",
        ),
    ] {
        let mut fake = Fake::new(work.path());
        fake.resolved = resolved;
        let error = install(&fake, &jdk(), work.path(), None).expect_err(code);
        assert_eq!(error.code(), code);
    }
}

#[test]
fn checksums_are_given_or_read_from_their_address() {
    let read = |value: Value| -> Result<Digest> {
        let resolved: Resolved = serde_json::from_value(value).expect("resolved");
        checksum(&resolved, |_| {
            Ok(format!(
                "{}  file.tar.gz\n{}",
                SHA.to_uppercase(),
                "C".repeat(128)
            ))
        })
    };
    let sha256 = |value: &str| Digest {
        algorithm: "sha256",
        value: value.into(),
    };
    assert_eq!(
        read(json!({ "url": "u", "filename": "f", "checksumUrl": "c" })).expect("read"),
        sha256(SHA)
    );
    assert_eq!(
        read(json!({ "url": "u", "filename": "f", "checksum": SHA })).expect("given"),
        sha256(SHA)
    );
    // SHA-512, as Apache publishes it, when the provider says so.
    let sha512 = read(
        json!({ "url": "u", "filename": "f", "checksumType": "SHA-512",
                               "checksumUrl": "c" }),
    )
    .expect("sha512");
    assert_eq!(
        sha512,
        Digest {
            algorithm: "sha512",
            value: "c".repeat(128)
        }
    );
    let short = read(
        json!({ "url": "u", "filename": "f", "checksumType": "sha512",
                             "checksum": SHA }),
    )
    .expect_err("a sha-256 is no sha-512");
    assert_eq!(short.code(), "toolchain.checksum-missing");
    let md5 = read(json!({ "url": "u", "filename": "f", "checksumType": "md5", "checksum": "x" }))
        .expect_err("md5");
    assert_eq!(md5.code(), "toolchain.checksum-unsupported");
    let short = read(json!({ "url": "u", "filename": "f", "checksum": "abc" })).expect_err("short");
    assert_eq!(short.code(), "toolchain.checksum-missing");
    let failed: Result<Digest> = checksum(
        &serde_json::from_value(json!({ "url": "u", "filename": "f", "checksumUrl": "c" }))
            .expect("resolved"),
        |_| Err(Error::new("download.http-status")),
    );
    assert_eq!(failed.expect_err("fetch").code(), "download.http-status");
}

#[test]
fn folder_names_keep_to_safe_characters() {
    let toolchain: crate::model::Toolchain = serde_json::from_value(json!({
        "kind": "jdk", "vendor": "my vendor/x", "version": "17.0.1", "arch": "x64",
        "home": "/x", "source": { "type": "manual" },
    }))
    .expect("toolchain");
    assert_eq!(folder_name(&toolchain), "my_vendor_x-17.0.1-x64");
}

#[test]
fn a_provider_may_name_what_installs_it() {
    let run = json!({ "run": { "program": "/b/brew", "args": ["install", "lua"] } });
    let installer = super::installer(&run).expect("read").expect("installer");
    assert_eq!(installer.program, Path::new("/b/brew"));
    assert_eq!(installer.args, ["install", "lua"]);
    let download = json!({ "url": "https://example.org/x.zip", "filename": "x.zip" });
    assert_eq!(super::installer(&download).expect("read"), None);
    assert!(super::installer(&json!({ "run": 1 })).is_err());
}
