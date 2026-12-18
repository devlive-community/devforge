use std::path::PathBuf;

use super::*;

const USER: &str = "package com.example;

import java.util.List;
import lombok.Getter;

@Getter
public class User<T extends Comparable<T>> extends Base {
    private final String name;
    @lombok.Setter private List<String> tags = List.of();
    public static final int LIMIT = 3;

    public String getName() { return name; }

    static class Inner {
        @Getter int count;
    }
}
";

fn file() -> SourceFile {
    SourceFile::parse(
        PathBuf::from("/p/src/com/example/User.java"),
        USER.to_string(),
    )
}

#[test]
fn a_file_is_described_by_its_annotated_types() {
    let wanted = |name: &str| name == "Getter" || name == "Setter";
    let request = file().augment_request(&wanted).expect("annotated");
    assert_eq!(request.package.as_deref(), Some("com.example"));
    assert_eq!(request.imports, ["java.util.List", "lombok.Getter"]);
    let names: Vec<&str> = request.types.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["User", "User.Inner"]);
    let user = &request.types[0];
    assert_eq!(user.kind, "class");
    assert_eq!(user.type_parameters, ["T extends Comparable<T>"]);
    assert_eq!(user.superclass.as_deref(), Some("Base"));
    assert_eq!(user.annotations[0].name, "Getter");
    let tags = &user.fields[1];
    assert_eq!(
        (tags.name.as_str(), tags.ty.as_str()),
        ("tags", "List<String>")
    );
    assert_eq!(tags.annotations[0].name, "lombok.Setter");
    assert!(!user.fields[0].initialized);
    assert!(user.fields[2].initialized);
    assert_eq!(user.fields[0].modifiers, ["private", "final"]);
    assert_eq!(user.methods[0].name, "getName");
    assert_eq!(user.types, ["Inner"]);
    // Nothing wanted: nothing to ask.
    assert!(
        file()
            .augment_request(&|name: &str| name == "Data")
            .is_none()
    );
}

#[test]
fn members_are_added_but_for_those_declared() {
    let augmented = file().with_members(&[
        TypeMembers {
            name: "User".into(),
            members: "public String getName() { return null; }
                public List<String> getTags() { return null; }
                public void setTags(List<String> tags) {}
                public User(String name) {}
                public static class UserBuilder { public UserBuilder name(String name) { return this; } }"
                .into(),
        },
        TypeMembers {
            name: "User.Inner".into(),
            members: "int getCount() { return 0; }".into(),
        },
        TypeMembers {
            name: "Missing".into(),
            members: "void x() {}".into(),
        },
    ]);
    let tree = augmented.tree();
    let (_, user) = tree.types().find(|(_, t)| t.name == "User").expect("User");
    let methods: Vec<String> = user
        .methods
        .iter()
        .map(|&id| tree[id].name.clone())
        .collect();
    // getName is declared once; the constructor is named after the class.
    assert_eq!(methods, ["getName", "getTags", "setTags", "User"]);
    let added = user
        .methods
        .iter()
        .map(|&id| &tree[id])
        .find(|m| m.name == "getTags")
        .expect("getTags");
    assert!(added.ast.is_none());
    assert!(tree.types().any(|(_, t)| t.name == "UserBuilder"));
    let (_, inner) = tree
        .types()
        .find(|(_, t)| t.name == "Inner")
        .expect("Inner");
    assert_eq!(inner.methods.len(), 1);
    // The file's text and own items are as they were.
    assert_eq!(augmented.text, USER);
    assert!(user.ast.is_some());
}

#[test]
fn types_are_written_as_in_the_file() {
    let stub = parse_stub(
        "class A { java.util.Map<String, ? extends Number>[] m; Outer<String>.Inner<int[]> i; }",
        "A",
    );
    let fields = &stub.types[0].fields;
    assert_eq!(
        written(&fields[0].ty),
        "java.util.Map<String, ? extends Number>[]"
    );
    assert_eq!(written(&fields[1].ty), "Outer<String>.Inner<int[]>");
}

#[test]
fn added_members_are_completed_in_other_files() {
    use std::sync::Arc;

    use devforge_java_resolve::ClassSet;

    use crate::Project;

    let mut classes = ClassSet::new();
    for class in ["java.lang.Object", "java.lang.String"] {
        classes.add_class(class);
    }
    let point = SourceFile::parse(
        PathBuf::from("/src/geo/Point.java"),
        "package geo; @Getter public class Point { private int x; }".to_string(),
    )
    .with_members(&[TypeMembers {
        name: "Point".into(),
        members: "public int getX() { return 0; }".into(),
    }]);
    let user = "package geo; class Use { void run(Point p) { p./*HERE*/ } }";
    let project = Project::new(
        classes,
        vec![
            Arc::new(point),
            Arc::new(SourceFile::parse(
                PathBuf::from("/src/geo/Use.java"),
                user.to_string(),
            )),
        ],
    );
    let text = user.replace("/*HERE*/", "");
    let offset = user.find("/*HERE*/").expect("here");
    let file = SourceFile::parse(PathBuf::from("/src/geo/Use.java"), text);
    let labels: Vec<String> = project
        .complete(&file, offset)
        .into_iter()
        .map(|c| c.label)
        .collect();
    assert!(labels.iter().any(|l| l.starts_with("getX")), "{labels:?}");
}
