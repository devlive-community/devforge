use std::path::PathBuf;
use std::sync::Arc;

use devforge_java_resolve::ClassSet;

use super::{replace_last, valid, word_starts};
use crate::{Project, Rename, Renaming, SourceFile};

const SHAPE: &str = "package geo;
/** Every Shape has an area. */
public interface Shape {
    double area();
}
";

const SQUARE: &str = "package geo;
public class Square implements Shape {
    private final double side;
    public Square(double side) { this.side = side; }
    public double area() { return side * side; }
    static Square unit() { return new Square(1); }
}
";

const USE: &str = "package app;
import geo.Shape;
import geo.Square;
class Use {
    double total(Shape shape) {
        Square square = new Square(2);
        double sum = shape.area() + square.area();
        String label = \"Square\";
        return sum;
    }
}
";

fn project() -> Project {
    let mut classes = ClassSet::new();
    classes.add_class("java.lang.Object");
    classes.add_class("java.lang.String");
    let files = [
        ("/src/geo/Shape.java", SHAPE),
        ("/src/geo/Square.java", SQUARE),
        ("/src/app/Use.java", USE),
    ]
    .map(|(path, text)| Arc::new(SourceFile::parse(PathBuf::from(path), text.to_string())));
    Project::new(classes, files.to_vec())
}

fn file(path: &str, text: &str) -> SourceFile {
    SourceFile::parse(PathBuf::from(path), text.to_string())
}

/// Each edit as `file:line:category`, lines from 1.
fn shown(project: &Project, rename: &Rename) -> Vec<String> {
    rename
        .edits
        .iter()
        .map(|edit| {
            let text = &project.file(&edit.path).expect("file").text;
            let line = text[..edit.start].matches('\n').count() + 1;
            let name = edit.path.file_name().expect("name").to_string_lossy();
            assert_eq!(&text[edit.start..edit.end], edit.old);
            format!("{name}:{line}:{}", edit.category)
        })
        .collect()
}

fn rename_at(
    path: &str,
    text: &str,
    word: &str,
    nth: usize,
    to: &str,
    mentions: bool,
) -> (Project, Rename) {
    let project = project();
    let offset = text.match_indices(word).nth(nth).expect("word").0;
    let renamed = project
        .rename(&file(path, text), offset, to, mentions)
        .expect("rename");
    (project, renamed)
}

#[test]
fn a_class_is_renamed_with_its_constructors_usages_and_file() {
    let (project, renamed) = rename_at("/src/app/Use.java", USE, "Square", 1, "Box", true);
    assert_eq!(
        shown(&project, &renamed),
        [
            "Use.java:3:code",
            "Use.java:6:code",
            "Use.java:6:code",
            "Use.java:8:string",
            "Square.java:2:code",
            "Square.java:4:code",
            "Square.java:6:code",
            "Square.java:6:code",
        ]
    );
    assert_eq!(
        renamed.moved,
        Some((
            PathBuf::from("/src/geo/Square.java"),
            PathBuf::from("/src/geo/Box.java")
        ))
    );
    assert!(renamed.conflicts.is_empty());

    // Without mentions only the code changes; a constructor renames its class.
    let (_, from_constructor) = rename_at(
        "/src/geo/Square.java",
        SQUARE,
        "Square(double",
        0,
        "Box",
        false,
    );
    assert_eq!(from_constructor.edits.len(), 7);
}

#[test]
fn a_method_is_renamed_with_what_it_overrides_and_what_overrides_it() {
    let (project, renamed) = rename_at("/src/app/Use.java", USE, "area", 0, "size", true);
    assert_eq!(
        shown(&project, &renamed),
        [
            "Use.java:7:code",
            "Use.java:7:code",
            "Shape.java:2:comment",
            "Shape.java:4:code",
            "Square.java:5:code"
        ]
    );
    // Asked from the implementation, the same family.
    let (_, from_implementation) =
        rename_at("/src/geo/Square.java", SQUARE, "area", 0, "size", false);
    assert_eq!(from_implementation.edits.len(), 4);
}

#[test]
fn fields_and_variables_conflict_with_names_already_taken() {
    let (project, field) = rename_at("/src/geo/Square.java", SQUARE, "side", 0, "length", false);
    assert_eq!(
        shown(&project, &field),
        [
            "Square.java:3:code",
            "Square.java:4:code",
            "Square.java:5:code",
            "Square.java:5:code"
        ]
    );
    assert!(field.conflicts.is_empty());

    let (_, local) = rename_at("/src/app/Use.java", USE, "sum", 0, "label", false);
    assert_eq!(local.edits.len(), 2);
    let keys: Vec<&str> = local.conflicts.iter().map(|c| c.key).collect();
    assert_eq!(keys, ["java.rename.variable-exists"]);

    let (_, class) = rename_at("/src/geo/Square.java", SQUARE, "Square", 0, "Shape", false);
    assert_eq!(class.conflicts[0].key, "java.rename.class-exists");
}

#[test]
fn what_is_not_the_sources_is_not_renamed() {
    let project = project();
    let use_file = file("/src/app/Use.java", USE);
    let string = USE.find("String").expect("String");
    assert_eq!(
        project.prepare_rename(&use_file, string),
        Renaming::Problem("java.rename.not-in-sources")
    );
    let local = USE.find("sum").expect("sum");
    let Renaming::Target(target) = project.prepare_rename(&use_file, local) else {
        panic!("a local can be renamed");
    };
    assert_eq!(
        (target.name.as_str(), target.text_occurrences),
        ("sum", false)
    );
    assert_eq!(
        project.prepare_rename(&use_file, USE.find("class").expect("class")),
        Renaming::Nothing
    );
    assert_eq!(
        project.rename(&use_file, local, "int", false),
        Err("java.rename.invalid-name")
    );
}

#[test]
fn names_are_checked_and_replaced() {
    assert!(valid("total2", false) && valid("$x", false) && valid("var", false));
    assert!(!valid("2x", false) && !valid("class", false) && !valid("null", false));
    assert!(!valid("var", true) && !valid("", true));
    assert_eq!(replace_last("geo.Square", "Box"), "geo.Box");
    assert_eq!(replace_last("geo.Outer$Inner", "Box"), "geo.Outer$Box");
    assert_eq!(word_starts("Square squares Square.", "Square"), [0, 15]);
}
