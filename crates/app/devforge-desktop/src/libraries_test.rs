use std::io::Write as _;
use std::path::Path;
use std::sync::Arc;

use devforge_base::{Error, PluginId};
use devforge_vfs::{ArchiveFileSystem, LocalFileSystem, Vfs};
use serde_json::{Value, json};

use super::{Libraries, libraries_def};
use crate::file_systems::{FileSystems, file_system};
use crate::workspace::{Workspaces, importer_def};

fn plugin() -> PluginId {
    PluginId::parse("com.example.toy").expect("id")
}

fn archive(path: &Path, files: &[&str]) {
    let mut writer = zip::ZipWriter::new(std::fs::File::create(path).expect("file"));
    for name in files {
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file(*name, options).expect("entry");
        writer.write_all(name.as_bytes()).expect("bytes");
    }
    writer.finish().expect("archive");
}

fn text(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

/// The path of what is in the archive at `path`.
fn inside(path: &Path, entry: &str) -> String {
    format!("jar:///{}!/{entry}", text(path).trim_start_matches('/'))
}

struct Fixture {
    dir: tempfile::TempDir,
    libraries: Libraries,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("temp");
        let root = devforge_base::path::canonical(dir.path()).expect("root");
        std::fs::create_dir_all(root.join("crate/src")).expect("folder");
        std::fs::write(root.join("crate/src/lib.rs"), "").expect("file");
        std::fs::write(root.join("toy.build"), "").expect("file");
        archive(
            &root.join("a.jar"),
            &[
                "org/example/A.class",
                "org/example/A$B.class",
                "org/example/in/C.class",
                "META-INF/x.txt",
            ],
        );
        archive(&root.join("a-sources.jar"), &["org/example/A.java"]);
        archive(&root.join("src.zip"), &["java.base/java/lang/String.java"]);

        let vfs = Arc::new(Vfs::new());
        vfs.register(Arc::new(LocalFileSystem::new()));
        vfs.register(Arc::new(ArchiveFileSystem::jar()));
        let file_systems = Arc::new(FileSystems::new(vfs));
        let decompiled = json!({ "scheme": "decompiled", "impl": "d", "opens": ["*.class"], "extension": "java" });
        file_systems
            .add(file_system(&plugin(), &decompiled).expect("def"))
            .expect("added");

        let workspaces = Arc::new(Workspaces::new(None).expect("workspaces"));
        let importer = json!({ "id": "toy", "impl": "i", "patterns": ["toy.build"] });
        workspaces.add(importer_def(&plugin(), &importer).expect("def"));
        let file =
            |name: &str| format!("file:///{}", text(&root.join(name)).trim_start_matches('/'));
        let (jar, sources) = (file("a.jar"), inside(&root.join("a-sources.jar"), ""));
        workspaces.set_caller(move |_, _, _, _| {
            Ok(json!({ "modules": [], "libraries": [
                { "name": "toy:a", "coordinates": "org:a:1", "classes": [jar], "sources": [sources] },
            ]}))
        });
        workspaces.open(&root);

        let libraries = Libraries::new(workspaces, file_systems);
        let payload =
            json!({ "id": "l", "impl": "l", "patterns": ["toy.build"], "schemes": ["named"] });
        libraries.add(libraries_def(&plugin(), &payload).expect("def"));
        let (folder, image) = (text(&root.join("crate")), inside(&root.join("src.zip"), ""));
        libraries.set_caller(move |_, _, method, _| match method {
            "libraries" => Ok(json!({ "libraries": [
                { "name": "crate 1", "classes": [folder] },
                { "name": "SDK", "sdk": true, "classes": ["jrt:///sdk/lib/modules!/", "jrt:///sdk!/"], "sources": [image] },
            ]})),
            "locate" => Ok(json!({ "archive": "java.base", "entry": "java/lang/String.class" })),
            _ => Err(Error::new("toy.unexpected")),
        });
        Self { dir, libraries }
    }

    fn root(&self) -> std::path::PathBuf {
        devforge_base::path::canonical(self.dir.path()).expect("root")
    }

    fn items(&self, parent: Option<&str>, compact: bool) -> Vec<Value> {
        self.libraries
            .items(&self.root(), parent, compact)
            .expect("items")
    }

    /// The names of the items opened one after the other to where `path` is, and its own.
    fn way(&self, path: &str) -> Vec<String> {
        let place = self.libraries.find(&self.root(), path);
        let open: Vec<String> = serde_json::from_value(place["open"].clone()).unwrap_or_default();
        let mut names = Vec::new();
        let mut level = self.items(None, true);
        for id in &open {
            let item = level.iter().find(|item| item["id"] == **id).expect("item");
            names.push(item["name"].as_str().expect("name").to_string());
            level = self.items(Some(id), true);
        }
        let target = place["path"]
            .as_str()
            .unwrap_or_default()
            .replace('\\', "/");
        while !target.is_empty() {
            let own = |item: &&Value| item["path"].as_str().expect("path").replace('\\', "/");
            let Some(item) = level.iter().find(|item| {
                let own = own(item);
                own == target || target.starts_with(&format!("{own}/"))
            }) else {
                break;
            };
            names.push(item["name"].as_str().expect("name").to_string());
            if own(&item) == target {
                break;
            }
            level = self.items(item["id"].as_str(), true);
        }
        names
    }
}

fn names(items: &[Value]) -> Vec<&str> {
    items
        .iter()
        .filter_map(|item| item["name"].as_str())
        .collect()
}

#[test]
fn libraries_of_the_model_and_of_plugins_are_listed_by_name() {
    let f = Fixture::new();
    let top = f.items(None, true);
    assert_eq!(names(&top), ["libraries"]);
    let all = f.items(Some("libraries"), true);
    assert_eq!(names(&all), ["SDK", "a:1", "crate 1"]);
    assert!(all.iter().all(|item| item["fixed"] == true));
}

#[test]
fn packages_and_classes_of_an_archive_are_shown() {
    let f = Fixture::new();
    let library = f.items(Some("libraries#toy:a"), true);
    assert_eq!(names(&library), ["META-INF", "org.example"]);
    let package = f.items(library[1]["id"].as_str(), true);
    // The class inside A is part of it.
    assert_eq!(names(&package), ["in", "A.class"]);
    assert_eq!(
        package[1]["path"],
        inside(&f.root().join("a.jar"), "org/example/A.class")
    );
    let apart = f.items(Some("libraries#toy:a"), false);
    assert_eq!(names(&apart), ["META-INF", "org"]);
}

#[test]
fn only_what_libraries_hold_is_listed() {
    let f = Fixture::new();
    let outside = format!("libraries:file://{}", text(&f.root()));
    let error = f.libraries.items(&f.root(), Some(&outside), true);
    assert_eq!(error.expect_err("refused").code(), "view.item.unknown");
    let unknown = f.libraries.items(&f.root(), Some("libraries#x"), true);
    assert_eq!(unknown.expect_err("refused").code(), "view.item.unknown");
}

#[test]
fn an_opened_file_is_found_however_it_was_opened() {
    let f = Fixture::new();
    let class = ["libraries", "a:1", "org.example", "A.class"];
    let jar = inside(&f.root().join("a.jar"), "org/example/A.class");
    assert_eq!(f.way(&jar), class);
    // Its source, its decompiled view and what a language server calls it.
    assert_eq!(
        f.way(&inside(
            &f.root().join("a-sources.jar"),
            "org/example/A.java"
        )),
        class
    );
    let viewed = jar
        .replace("jar:///", "decompiled:///jar/")
        .replace(".class", ".java");
    assert_eq!(f.way(&viewed), class);
    let named = devforge_lsp_bridge::uri::location_path(&jar).expect("a path");
    assert_eq!(f.way(&named), class);
    let source = f.root().join("crate/src/lib.rs");
    assert_eq!(
        f.way(&source.display().to_string()),
        ["libraries", "crate 1", "src", "lib.rs"]
    );
}

#[test]
fn a_class_of_an_sdk_is_found_in_its_sources() {
    let f = Fixture::new();
    let class = ["libraries", "SDK", "java.base", "java.lang", "String.java"];
    assert_eq!(
        f.way("decompiled:///jrt/sdk/lib/modules!/java.base/java/lang/String.java"),
        class
    );
    // One only the plugin can place.
    assert_eq!(f.way("named:///x/String.java"), class);
}

#[test]
fn a_file_of_the_project_is_in_no_library() {
    let f = Fixture::new();
    let own = f.root().join("toy.build").display().to_string();
    assert_eq!(f.libraries.find(&f.root(), &own), Value::Null);
}
