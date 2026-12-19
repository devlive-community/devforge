use std::path::PathBuf;
use std::sync::Arc;

use devforge_java_resolve::ClassSet;

use crate::{Deleting, Project, Rename, SourceFile};

const BOX: &str = "package store;
public class Box {
    private int size = 1;
    private int unused, kept = 2;

    int size() {
        return size + kept;
    }

    int grow(int by, int times) {
        int spare = 3;
        return size * times;
    }

    void again() {
        grow(1, 2);
    }
}
";

const LABEL: &str = "package store;
class Label {
    String text() {
        return \"label\";
    }
}
";

const USER: &str = "package store;
class User {
    int use(Box box) {
        return box.size();
    }
}
";

fn files() -> [(&'static str, &'static str); 3] {
    [
        ("/src/store/Box.java", BOX),
        ("/src/store/Label.java", LABEL),
        ("/src/store/User.java", USER),
    ]
}

fn project() -> Project {
    let mut classes = ClassSet::new();
    classes.add_class("java.lang.Object");
    classes.add_class("java.lang.String");
    let files = files()
        .map(|(path, text)| Arc::new(SourceFile::parse(PathBuf::from(path), text.to_string())));
    Project::new(classes, files.to_vec())
}

fn file(path: &str) -> SourceFile {
    let (_, text) = files().into_iter().find(|(p, _)| *p == path).expect("file");
    SourceFile::parse(PathBuf::from(path), text.to_string())
}

fn applied(path: &str, rename: &Rename) -> String {
    let (_, text) = files().into_iter().find(|(p, _)| *p == path).expect("file");
    let mut text = text.to_string();
    for edit in rename
        .edits
        .iter()
        .rev()
        .filter(|e| e.path.ends_with(path.trim_start_matches('/')))
    {
        assert_eq!(&text[edit.start..edit.end], edit.old);
        text.replace_range(edit.start..edit.end, &edit.text);
    }
    text
}

fn delete(path: &str, at: &str) -> Rename {
    let source = file(path);
    let offset = source.text.find(at).expect("at");
    project().safe_delete(&source, offset).expect("deleted")
}

#[test]
fn an_unused_field_declarator_and_local_go_without_warnings() {
    let rename = delete("/src/store/Box.java", "unused");
    assert!(rename.conflicts.is_empty(), "{:?}", rename.conflicts);
    assert!(applied("/src/store/Box.java", &rename).contains("    private int kept = 2;\n"));

    let rename = delete("/src/store/Box.java", "spare");
    assert!(rename.conflicts.is_empty());
    assert!(
        applied("/src/store/Box.java", &rename)
            .contains("int grow(int by, int times) {\n        return size * times;")
    );
}

#[test]
fn usages_are_warnings_of_what_would_break() {
    let source = file("/src/store/Box.java");
    let offset = source.text.find("size() {").expect("method");
    assert_eq!(
        project().prepare_safe_delete(&source, offset),
        Deleting::Target {
            kind: "method",
            name: "size".to_string(),
            usages: 1,
        }
    );
    let rename = delete("/src/store/Box.java", "size() {");
    assert_eq!(rename.conflicts.len(), 1);
    assert_eq!(rename.conflicts[0].severity, "warning");
    assert_eq!(rename.conflicts[0].key, "java.safeDelete.used");
    assert!(
        rename.conflicts[0]
            .at
            .as_ref()
            .is_some_and(|at| at.path.ends_with("User.java"))
    );
    assert!(!applied("/src/store/Box.java", &rename).contains("int size()"));
}

#[test]
fn a_parameter_leaves_its_method_and_every_call() {
    let rename = delete("/src/store/Box.java", "by, int");
    assert!(rename.conflicts.is_empty(), "{:?}", rename.conflicts);
    let text = applied("/src/store/Box.java", &rename);
    assert!(text.contains("int grow(int times) {"));
    assert!(text.contains("grow(2);"));
}

#[test]
fn a_class_alone_in_its_file_takes_the_file() {
    let rename = delete("/src/store/Label.java", "Label");
    assert!(rename.conflicts.is_empty());
    assert!(rename.edits.is_empty());
    assert_eq!(rename.deleted, [PathBuf::from("/src/store/Label.java")]);
}
