use std::path::PathBuf;
use std::sync::Arc;

use devforge_java_resolve::ClassSet;

use crate::{Project, Rename, SourceFile};

const TEXT: &str = "package shop;
class Names {
    String name;
    int size;

    Names(String name, int size) {
        name = name;
        this.size = this.size;
    }

    boolean same(String other, Object any) {
        if (name == other) {
            return true;
        }
        boolean literal = other != \"x\";
        boolean objects = any == other;
        boolean nothing = other == null;
        return size == 1;
    }
}
";

fn project() -> (Project, SourceFile) {
    let mut classes = ClassSet::new();
    classes.add_class("java.lang.Object");
    classes.add_class("java.lang.String");
    let path = PathBuf::from("/src/shop/Names.java");
    let file = SourceFile::parse(path.clone(), TEXT.to_string());
    let project = Project::new(classes, vec![Arc::new(file)]);
    (project, SourceFile::parse(path, TEXT.to_string()))
}

fn applied(rename: &Rename) -> String {
    let mut out = TEXT.to_string();
    for edit in rename.edits.iter().rev() {
        out.replace_range(edit.start..edit.end, &edit.text);
    }
    out
}

#[test]
fn strings_compared_by_reference_and_self_assignments_are_warned_about() {
    let (project, file) = project();
    let found: Vec<(&str, String)> = project
        .probable_bugs(&file)
        .into_iter()
        .map(|d| {
            let text = TEXT[d.start as usize..d.end as usize].to_string();
            (d.key, text)
        })
        .collect();
    assert_eq!(
        found,
        [
            ("java.bugs.self-assignment", "name = name".to_string()),
            (
                "java.bugs.self-assignment",
                "this.size = this.size".to_string()
            ),
            ("java.bugs.string-equality", "name == other".to_string()),
            ("java.bugs.string-equality", "other != \"x\"".to_string()),
        ]
    );
}

#[test]
fn equals_replaces_the_comparison_and_self_assignments_are_removed() {
    let (project, file) = project();
    let at = |text: &str| TEXT.find(text).expect("place");
    let fixes = project.quick_fixes(&file, at("name == other"));
    assert_eq!(fixes[0].title, "java.fix.useEquals");
    let (_, rename) = project
        .quick_fix(&file, at("name == other"), &fixes[0].id)
        .expect("equals");
    assert!(applied(&rename).contains("if (name.equals(other))"));
    let fixes = project.quick_fixes(&file, at("other != \"x\""));
    let (_, rename) = project
        .quick_fix(&file, at("other != \"x\""), &fixes[0].id)
        .expect("equals");
    assert!(applied(&rename).contains("boolean literal = !\"x\".equals(other);"));

    let fixes = project.quick_fixes(&file, at("name = name"));
    assert_eq!(fixes[0].title, "java.fix.removeAssignment");
    let (_, rename) = project
        .quick_fix(&file, at("name = name"), &fixes[0].id)
        .expect("remove");
    assert!(applied(&rename).contains("int size) {\n        this.size = this.size;"));
}
