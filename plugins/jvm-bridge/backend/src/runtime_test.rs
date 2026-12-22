use std::cell::RefCell;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};

use super::{JAVA, Runtime, Steps, find_home, folder_name, installed, provision};
use crate::adoptium::Release;

const JAVAC: &str = if cfg!(windows) { "javac.exe" } else { "javac" };

/// Writes a `.tar.gz` holding `files` (path, text) to `path`.
fn tar_gz(path: &Path, files: &[(&str, &str)]) {
    let file = File::create(path).expect("create");
    let gz = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
    let mut builder = tar::Builder::new(gz);
    for (name, text) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(text.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        builder
            .append_data(&mut header, name, text.as_bytes())
            .expect("entry");
    }
    builder.into_inner().expect("gz").finish().expect("finish");
}

fn release(name: &str) -> Release {
    Release {
        name: name.into(),
        version: "25.0.2.1+4".into(),
        url: "https://example.org/jre.tar.gz".into(),
        filename: "jre.tar.gz".into(),
        sha256: "ab".repeat(32),
        size: Some(1),
    }
}

/// Steps that "download" a prepared archive.
struct Fake {
    data: PathBuf,
    release: Release,
    files: Vec<(String, String)>,
    broken: bool,
    cancel: bool,
    steps: RefCell<Vec<String>>,
    downloads: RefCell<usize>,
}

impl Fake {
    fn new(data: &Path, files: &[(&str, &str)]) -> Self {
        Self {
            data: data.to_path_buf(),
            release: release("jdk-25.0.2.1+4"),
            // A JDK: a compiler beside each launcher.
            files: files
                .iter()
                .flat_map(|(path, text)| {
                    let compiler = path
                        .strip_suffix(JAVA)
                        .map(|bin| (format!("{bin}{JAVAC}"), text.to_string()));
                    std::iter::once((path.to_string(), text.to_string())).chain(compiler)
                })
                .collect(),
            broken: false,
            cancel: false,
            steps: RefCell::new(Vec::new()),
            downloads: RefCell::new(0),
        }
    }
}

impl Steps for Fake {
    fn step(&self, step: &str) {
        self.steps.borrow_mut().push(step.to_string());
    }

    fn release(&self) -> Result<Release> {
        Ok(self.release.clone())
    }

    fn download(&self, _release: &Release, path: &str) -> Result<PathBuf> {
        *self.downloads.borrow_mut() += 1;
        let target = self.data.join(path);
        fs::create_dir_all(target.parent().expect("parent")).expect("dir");
        let files: Vec<(&str, &str)> = self
            .files
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        tar_gz(&target, &files);
        Ok(target)
    }

    fn cancelled(&self) -> bool {
        self.cancel
    }

    fn check(&self, java: &Path) -> Result<()> {
        if self.broken || !java.is_file() {
            return Err(Error::new("bridge.runtime-broken").with("reason", "test"));
        }
        Ok(())
    }
}

const RELEASE_25: &str = "JAVA_VERSION=\"25.0.2\"\nJAVA_RUNTIME_VERSION=\"25.0.2.1+4-LTS\"\n";

fn mac_files() -> Vec<(String, &'static str)> {
    vec![
        (format!("jdk-25.0.2.1+4-jre/Contents/Home/bin/{JAVA}"), "#!"),
        (
            "jdk-25.0.2.1+4-jre/Contents/Home/release".into(),
            RELEASE_25,
        ),
        ("jdk-25.0.2.1+4-jre/Contents/Info.plist".into(), "<plist/>"),
    ]
}

fn borrowed<'a>(files: &'a [(String, &'static str)]) -> Vec<(&'a str, &'a str)> {
    files.iter().map(|(a, b)| (a.as_str(), *b)).collect()
}

#[test]
fn a_runtime_is_downloaded_unpacked_checked_and_recorded() {
    let temp = tempfile::tempdir().expect("temp");
    let data = temp.path();
    let files = mac_files();
    let fake = Fake::new(data, &borrowed(&files));
    let runtime = provision(&fake, data).expect("provisioned");
    let folder = data.join("runtime").join(folder_name("jdk-25.0.2.1+4"));
    assert_eq!(runtime.home, folder.join("Contents/Home"));
    assert_eq!(runtime.java, folder.join("Contents/Home/bin").join(JAVA));
    assert_eq!(runtime.version, "25.0.2.1+4-LTS");
    assert_eq!(
        *fake.steps.borrow(),
        [
            "task.runtime.resolve",
            "task.runtime.download",
            "task.runtime.unpack",
            "task.runtime.verify"
        ]
    );
    assert_eq!(installed(data), Some(runtime));
    assert!(
        !data.join("downloads/jre.tar.gz").exists(),
        "the archive is removed"
    );
    let left: Vec<String> = fs::read_dir(data.join("runtime"))
        .expect("runtime")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(left.len(), 2, "the runtime and current.json only: {left:?}");
}

#[test]
fn a_newer_release_replaces_the_old_one() {
    let temp = tempfile::tempdir().expect("temp");
    let data = temp.path();
    let files = mac_files();
    provision(&Fake::new(data, &borrowed(&files)), data).expect("first");
    let old = data.join("runtime").join(folder_name("jdk-25.0.2.1+4"));
    assert!(old.is_dir());

    let mut newer = Fake::new(
        data,
        &[
            (&format!("jdk-25.0.3+9-jre/bin/{JAVA}"), "#!"),
            ("jdk-25.0.3+9-jre/release", "JAVA_VERSION=\"25.0.3\"\n"),
        ],
    );
    newer.release = release("jdk-25.0.3+9");
    let runtime = provision(&newer, data).expect("second");
    assert_eq!(runtime.version, "25.0.3");
    assert!(!old.exists(), "the old runtime is removed");
    assert_eq!(installed(data), Some(runtime));
}

#[test]
fn a_release_already_unpacked_is_not_downloaded_again() {
    let temp = tempfile::tempdir().expect("temp");
    let data = temp.path();
    let files = mac_files();
    provision(&Fake::new(data, &borrowed(&files)), data).expect("first");
    fs::remove_file(data.join("runtime/current.json")).expect("forget");
    assert_eq!(installed(data), None);

    let again = Fake::new(data, &borrowed(&files));
    provision(&again, data).expect("again");
    assert_eq!(*again.downloads.borrow(), 0);
    assert!(installed(data).is_some());
}

#[test]
fn a_broken_or_wrong_runtime_leaves_the_one_in_use() {
    let temp = tempfile::tempdir().expect("temp");
    let data = temp.path();
    let files = mac_files();
    let first = provision(&Fake::new(data, &borrowed(&files)), data).expect("first");

    let mut broken = Fake::new(
        data,
        &[
            (&format!("jdk-25.0.3+9-jre/bin/{JAVA}"), "#!"),
            ("jdk-25.0.3+9-jre/release", RELEASE_25),
        ],
    );
    broken.release = release("jdk-25.0.3+9");
    broken.broken = true;
    let error = provision(&broken, data).expect_err("broken");
    assert_eq!(error.code(), "bridge.runtime-broken");

    let mut wrong = Fake::new(
        data,
        &[
            (&format!("jdk-17.0.9+9-jre/bin/{JAVA}"), "#!"),
            ("jdk-17.0.9+9-jre/release", "JAVA_VERSION=\"17.0.9\"\n"),
        ],
    );
    wrong.release = release("jdk-17.0.9+9");
    let error = provision(&wrong, data).expect_err("wrong version");
    assert_eq!(error.code(), "bridge.runtime-broken");

    let mut empty = Fake::new(data, &[("readme.txt", "no java here")]);
    empty.release = release("jdk-25.0.4+1");
    let error = provision(&empty, data).expect_err("no runtime");
    assert_eq!(error.code(), "bridge.runtime-invalid");

    let mut cancelled = Fake::new(data, &borrowed(&files));
    cancelled.release = release("jdk-25.0.5+1");
    cancelled.cancel = true;
    let error = provision(&cancelled, data).expect_err("cancelled");
    assert_eq!(error.code(), "task.cancelled");

    assert_eq!(installed(data), Some(first), "still the first runtime");
    let hidden = fs::read_dir(data.join("runtime"))
        .expect("runtime")
        .flatten()
        .any(|e| e.file_name().to_string_lossy().starts_with('.'));
    assert!(!hidden, "no unpacking folder is left");
}

#[test]
fn a_runtime_gone_or_of_another_version_is_not_in_use() {
    let temp = tempfile::tempdir().expect("temp");
    let data = temp.path();
    let files = mac_files();
    let runtime = provision(&Fake::new(data, &borrowed(&files)), data).expect("first");
    let other = Runtime {
        version: "17.0.9".into(),
        ..runtime.clone()
    };
    fs::write(
        data.join("runtime/current.json"),
        serde_json::to_string(&other).expect("json"),
    )
    .expect("write");
    assert_eq!(installed(data), None);
    fs::remove_dir_all(&runtime.home).expect("rm");
    assert_eq!(installed(data), None);
}

#[test]
fn homes_are_found_plain_or_in_a_mac_bundle() {
    let temp = tempfile::tempdir().expect("temp");
    let plain = temp.path().join("plain/jdk");
    fs::create_dir_all(plain.join("bin")).expect("bin");
    fs::write(plain.join("bin").join(JAVA), "").expect("java");
    assert_eq!(find_home(&temp.path().join("plain")).expect("plain"), plain);
    let error = find_home(temp.path()).expect_err("none");
    assert_eq!(error.code(), "bridge.runtime-invalid");
    assert_eq!(folder_name("jdk-25.0.2.1+4"), "jdk-25.0.2.1-4-jdk");
    assert_eq!(folder_name("../x"), "-x-jdk");
}

#[test]
fn a_jre_is_neither_kept_nor_installed() {
    let temp = tempfile::tempdir().expect("temp");
    let data = temp.path();
    let files = mac_files();
    let runtime = provision(&Fake::new(data, &borrowed(&files)), data).expect("first");
    fs::remove_file(runtime.home.join("bin").join(JAVAC)).expect("a JRE now");
    assert_eq!(installed(data), None);

    let mut jre = Fake::new(data, &borrowed(&files));
    jre.files.retain(|(path, _)| !path.ends_with(JAVAC));
    let error = provision(&jre, data).expect_err("a JRE");
    assert_eq!(error.code(), "bridge.runtime-broken");
}
