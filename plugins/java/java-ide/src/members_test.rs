use std::path::PathBuf;
use std::sync::Arc;

use devforge_java_resolve::ClassSet;

use crate::{MemberMove, MovingMembers, Project, Rename, SourceFile};

const SHAPE: &str = "package geo;

public abstract class Shape {
    protected String name;
}
";

const SIZED: &str = "package geo;

public interface Sized {
}
";

const CIRCLE: &str = "package geo.round;

import geo.Shape;
import java.util.List;

public class Circle extends Shape implements geo.Sized {
    private double radius;
    private List<String> marks;

    public double area() {
        return Math.PI * radius * radius;
    }

    public String label() {
        return name + \"!\";
    }

    double half() {
        return 0.5;
    }
}
";

const SQUARE: &str = "package geo;

public class Square extends Shape {
    int side;
}
";

const OVAL: &str = "package geo;

public class Oval extends Shape {
    String describe() {
        return \"oval\";
    }
}
";

const SHOW: &str = "package geo;

class Show {
    String show(Shape shape) {
        return shape.describe();
    }
}
";

fn files() -> [(&'static str, &'static str); 6] {
    [
        ("/src/geo/Shape.java", SHAPE),
        ("/src/geo/Sized.java", SIZED),
        ("/src/geo/round/Circle.java", CIRCLE),
        ("/src/geo/Square.java", SQUARE),
        ("/src/geo/Oval.java", OVAL),
        ("/src/geo/Show.java", SHOW),
    ]
}

fn project(shape: &str) -> Project {
    let mut classes = ClassSet::new();
    classes.add_class("java.lang.Object");
    classes.add_class("java.lang.String");
    classes.add_class("java.lang.Math");
    classes.add_class("java.util.List");
    let files = files().map(|(path, text)| {
        let text = if path.ends_with("Shape.java") {
            shape
        } else {
            text
        };
        Arc::new(SourceFile::parse(PathBuf::from(path), text.to_string()))
    });
    Project::new(classes, files.to_vec())
}

fn file(path: &str, shape: &str) -> SourceFile {
    let (_, text) = files().into_iter().find(|(p, _)| *p == path).expect("file");
    let text = if path.ends_with("Shape.java") {
        shape
    } else {
        text
    };
    SourceFile::parse(PathBuf::from(path), text.to_string())
}

fn applied(path: &str, shape: &str, rename: &Rename) -> String {
    let mut text = file(path, shape).text;
    for edit in rename
        .edits
        .iter()
        .rev()
        .filter(|e| e.path.as_path() == std::path::Path::new(path))
    {
        assert_eq!(&text[edit.start..edit.end], edit.old);
        text.replace_range(edit.start..edit.end, &edit.text);
    }
    text
}

fn ids(path: &str, shape: &str, starts: &[&str]) -> Vec<usize> {
    let text = file(path, shape).text;
    starts
        .iter()
        .map(|s| text.find(s).expect("member"))
        .collect()
}

fn moving(path: &str, shape: &str, at: &str, asked: MemberMove) -> Result<Rename, &'static str> {
    let source = file(path, shape);
    let offset = source.text.find(at).expect("at");
    project(shape).move_members(&source, offset, &asked)
}

#[test]
fn the_members_and_where_they_can_go_are_offered() {
    let source = file("/src/geo/round/Circle.java", SHAPE);
    let offset = source.text.find("area()").expect("area");
    let MovingMembers::Target {
        class,
        members,
        targets,
    } = project(SHAPE).prepare_members(&source, offset, true)
    else {
        panic!("members");
    };
    assert_eq!(class, "geo.round.Circle");
    let names: Vec<&str> = members.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["radius", "marks", "area()", "label()", "half()"]);
    assert!(members[2].selected && members[2].can_be_abstract);
    let targets: Vec<(&str, bool)> = targets
        .iter()
        .map(|t| (t.binary.as_str(), t.interface))
        .collect();
    assert_eq!(targets, [("geo.Shape", false), ("geo.Sized", true)]);
}

#[test]
fn a_field_pulled_up_takes_its_imports_and_a_method_using_it_follows() {
    let path = "/src/geo/round/Circle.java";
    let rename = moving(
        path,
        SHAPE,
        "marks",
        MemberMove {
            up: true,
            members: ids(
                path,
                SHAPE,
                &["private List<String> marks", "double half()"],
            ),
            target: Some("geo.Shape".to_string()),
            abstract_members: Vec::new(),
        },
    )
    .expect("moved");
    assert!(rename.conflicts.is_empty(), "{:?}", rename.conflicts);
    let shape = applied("/src/geo/Shape.java", SHAPE, &rename);
    assert_eq!(
        shape,
        "package geo;\n\nimport java.util.List;\n\npublic abstract class Shape {\n    protected String name;\n\n    private List<String> marks;\n\n    double half() {\n        return 0.5;\n    }\n}\n"
    );
    let circle = applied(path, SHAPE, &rename);
    assert!(!circle.contains("marks"));
    assert!(!circle.contains("half"));
}

#[test]
fn a_method_using_what_stays_is_an_error_unless_it_keeps_its_body() {
    let path = "/src/geo/round/Circle.java";
    let asked = |abstract_members| MemberMove {
        up: true,
        members: ids(path, SHAPE, &["public double area()"]),
        target: Some("geo.Shape".to_string()),
        abstract_members,
    };
    let rename = moving(path, SHAPE, "area", asked(Vec::new())).expect("moved");
    assert_eq!(rename.conflicts[0].key, "java.members.uses");
    let rename = moving(
        path,
        SHAPE,
        "area",
        asked(ids(path, SHAPE, &["public double area()"])),
    )
    .expect("moved");
    assert!(rename.conflicts.is_empty(), "{:?}", rename.conflicts);
    assert!(
        applied("/src/geo/Shape.java", SHAPE, &rename)
            .contains("    public abstract double area();\n}")
    );
    assert!(applied(path, SHAPE, &rename).contains("    @Override\n    public double area() {"));
}

#[test]
fn into_an_interface_a_method_is_declared_and_stays_public() {
    let path = "/src/geo/round/Circle.java";
    let rename = moving(
        path,
        SHAPE,
        "half",
        MemberMove {
            up: true,
            members: ids(path, SHAPE, &["double half()"]),
            target: Some("geo.Sized".to_string()),
            abstract_members: ids(path, SHAPE, &["double half()"]),
        },
    )
    .expect("moved");
    assert!(rename.conflicts.is_empty(), "{:?}", rename.conflicts);
    assert_eq!(
        applied("/src/geo/Sized.java", SHAPE, &rename),
        "package geo;\n\npublic interface Sized {\n    double half();\n}\n"
    );
    assert!(applied(path, SHAPE, &rename).contains("    @Override\n    public double half() {"));
}

#[test]
fn pushed_down_members_go_into_every_subclass_and_break_uses_through_the_class() {
    let shape = "package geo;

public abstract class Shape {
    protected String name;

    String describe() {
        return name;
    }
}
";
    let path = "/src/geo/Shape.java";
    let asked = |abstract_members| MemberMove {
        up: false,
        members: ids(path, shape, &["String describe()"]),
        target: None,
        abstract_members,
    };
    let rename = moving(path, shape, "describe", asked(Vec::new())).expect("moved");
    assert!(
        rename
            .conflicts
            .iter()
            .any(|c| c.key == "java.members.used")
    );
    assert!(
        rename
            .conflicts
            .iter()
            .any(|c| c.key == "java.members.kept"
                && c.params.contains(&("class", "Oval".to_string())))
    );
    let square = applied("/src/geo/Square.java", shape, &rename);
    assert!(
        square.contains("    int side;\n\n    String describe() {\n        return name;\n    }\n}")
    );

    let rename = moving(
        path,
        shape,
        "describe",
        asked(ids(path, shape, &["String describe()"])),
    )
    .expect("moved");
    assert!(
        !rename.conflicts.iter().any(|c| c.severity == "error"),
        "{:?}",
        rename.conflicts
    );
    assert!(applied(path, shape, &rename).contains("    abstract String describe();\n}"));
    assert!(
        applied("/src/geo/Square.java", shape, &rename)
            .contains("    @Override\n    String describe() {")
    );
}
