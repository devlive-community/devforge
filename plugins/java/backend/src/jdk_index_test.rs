use std::cell::RefCell;
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_index::SharedIndex;
use devforge_java_stubs::{CLASSES, INDEXES};
use serde_json::{Value, json};

use super::{Kernel, Progress, mount};

/// The IDE's side: bundles in a folder, mounted when they are there.
struct FakeKernel {
    dir: PathBuf,
    mounted: RefCell<HashSet<String>>,
    tasks: RefCell<Vec<(String, Value, bool)>>,
    methods: RefCell<Vec<String>>,
}

impl FakeKernel {
    fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
            mounted: RefCell::default(),
            tasks: RefCell::default(),
            methods: RefCell::default(),
        }
    }

    fn path(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{key}.dfsi"))
    }
}

impl Kernel for FakeKernel {
    fn request(&self, method: &str, params: Value) -> Result<Value> {
        self.methods.borrow_mut().push(method.to_string());
        let key = params["key"].as_str().unwrap_or_default().to_string();
        match method {
            "index/shared/mount" => {
                assert!(
                    params["base"].as_str().is_some_and(|base| !base.is_empty()),
                    "a JDK's bundle is mounted with the JDK's folder"
                );
                let there = self.path(&key).is_file();
                if there {
                    self.mounted.borrow_mut().insert(key);
                }
                Ok(json!({ "mounted": there }))
            }
            "index/shared/locate" => {
                let versions: serde_json::Map<String, Value> = INDEXES
                    .iter()
                    .map(|id| (id.to_string(), json!(9)))
                    .collect();
                Ok(json!({ "path": self.path(&key), "present": false, "versions": versions }))
            }
            _ => Err(Error::new("process.rpc.method-not-found")),
        }
    }

    fn task(
        &self,
        key: &str,
        params: Value,
        work: &mut dyn FnMut(&mut Progress<'_>) -> Result<()>,
    ) -> Result<()> {
        let outcome = work(&mut |_| Ok(()));
        self.tasks
            .borrow_mut()
            .push((key.to_string(), params, outcome.is_ok()));
        outcome
    }
}

/// A JDK 8 layout whose `rt.jar` holds one class.
fn jdk8(home: &Path) {
    let class = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../java-stubs/fixtures/classes/demo/Outer.class");
    std::fs::create_dir_all(home.join("jre/lib")).expect("dirs");
    std::fs::write(home.join("release"), "JAVA_VERSION=\"1.8.0_1\"\n").expect("release");
    let file = std::fs::File::create(home.join("jre/lib/rt.jar")).expect("jar");
    let mut jar = zip::ZipWriter::new(file);
    jar.start_file("demo/Outer.class", zip::write::SimpleFileOptions::default())
        .expect("start");
    jar.write_all(&std::fs::read(class).expect("class"))
        .expect("write");
    jar.finish().expect("finish");
}

#[test]
fn a_missing_bundle_is_built_in_a_task_then_mounted() {
    let home = tempfile::tempdir().expect("temp");
    let dir = tempfile::tempdir().expect("temp");
    jdk8(home.path());
    let kernel = FakeKernel::new(dir.path());
    mount(&kernel, Path::new("/p"), home.path()).expect("mounts");
    let tasks = kernel.tasks.borrow().clone();
    assert_eq!(tasks.len(), 1);
    assert!(
        tasks[0].0.starts_with("jdk-index:jdk-1.8.0_1-"),
        "{tasks:?}"
    );
    assert!(tasks[0].2);
    assert_eq!(kernel.mounted.borrow().len(), 1);
    let key = kernel.mounted.borrow().iter().next().cloned().expect("key");
    let bundle = SharedIndex::open(&kernel.path(&key)).expect("bundle");
    assert_eq!(
        bundle.get(CLASSES, 9, b"Outer").len(),
        1,
        "at the versions the IDE gave"
    );

    // Mounted in another project: built once.
    kernel.methods.borrow_mut().clear();
    mount(&kernel, Path::new("/q"), home.path()).expect("mounts");
    assert_eq!(kernel.tasks.borrow().len(), 1);
    assert_eq!(*kernel.methods.borrow(), ["index/shared/mount"]);
}

#[test]
fn a_folder_that_is_no_jdk_mounts_nothing() {
    let home = tempfile::tempdir().expect("temp");
    let dir = tempfile::tempdir().expect("temp");
    let kernel = FakeKernel::new(dir.path());
    let error = mount(&kernel, Path::new("/p"), home.path()).expect_err("no JDK");
    assert_eq!(error.code(), "java.jdk.invalid");
    assert!(kernel.methods.borrow().is_empty());
}

#[test]
fn build_shared_writes_the_bundle_of_a_jdk() {
    let home = tempfile::tempdir().expect("temp");
    let dir = tempfile::tempdir().expect("temp");
    jdk8(home.path());
    let versions: serde_json::Map<String, Value> = INDEXES
        .iter()
        .map(|id| (id.to_string(), json!(4)))
        .collect();
    let answer = super::build_shared(json!({
        "kind": "jdk", "input": home.path(), "dir": dir.path(), "versions": versions,
    }))
    .expect("builds");
    assert_eq!(answer["files"], json!(1));
    let path = PathBuf::from(answer["path"].as_str().expect("path"));
    let bundle = SharedIndex::open(&path).expect("bundle");
    assert_eq!(bundle.key(), answer["key"].as_str().expect("key"));
    assert_eq!(bundle.get(CLASSES, 4, b"Outer").len(), 1);

    let other = super::build_shared(json!({
        "kind": "maven", "input": home.path(), "dir": dir.path(), "versions": {},
    }))
    .expect_err("kind");
    assert_eq!(other.code(), "java.shared.kind-unsupported");
    let none = super::build_shared(json!({
        "kind": "jdk", "input": home.path(), "dir": dir.path(), "versions": {},
    }))
    .expect_err("no indexes");
    assert_eq!(none.code(), "java.shared.no-indexes");
}
