use std::path::PathBuf;
use std::sync::Arc;

use devforge_java_resolve::ClassSet;

use super::Moving;
use crate::{Project, Rename, SourceFile};

const SHAPE: &str = "package geo;
public interface Shape { double area(); }
";

const SQUARE: &str = "package geo;
public class Square implements Shape {
    public double area() { return 1; }
}
";

const NEAR: &str = "package geo;
class Near {
    Square square;
}
";

const USE: &str = "package app;
import geo.Shape;
import geo.Square;
class Use {
    Shape shape = new geo.Square();
}
";

const OTHER_SHAPE: &str = "package app;
public class Shape {}
";

fn project() -> Project {
    let mut classes = ClassSet::new();
    classes.add_class("java.lang.Object");
    let files = [
        ("/src/geo/Shape.java", SHAPE),
        ("/src/geo/Square.java", SQUARE),
        ("/src/geo/Near.java", NEAR),
        ("/src/app/Use.java", USE),
        ("/src/app/Shape.java", OTHER_SHAPE),
    ]
    .map(|(path, text)| Arc::new(SourceFile::parse(PathBuf::from(path), text.to_string())));
    Project::new(classes, files.to_vec())
}

fn file(path: &str, text: &str) -> SourceFile {
    SourceFile::parse(PathBuf::from(path), text.to_string())
}

/// Each edit as `file:line:old->text`, lines from 1.
fn shown(project: &Project, moved: &Rename) -> Vec<String> {
    moved
        .edits
        .iter()
        .map(|edit| {
            let text = &project.file(&edit.path).expect("file").text;
            assert_eq!(&text[edit.start..edit.end], edit.old);
            let line = text[..edit.start].matches('\n').count() + 1;
            let name = edit.path.file_name().expect("name").to_string_lossy();
            format!(
                "{name}:{line}:{}->{}",
                edit.old,
                edit.text.replace('\n', "⏎")
            )
        })
        .collect()
}

fn moves(moved: &Rename) -> Vec<(String, String)> {
    moved
        .moved
        .iter()
        // With `/` between folders whatever the system joined them with.
        .map(|(from, to)| {
            let text = |path: &std::path::Path| path.display().to_string().replace('\\', "/");
            (text(from), text(to))
        })
        .collect()
}

#[test]
fn a_class_moves_with_its_file_and_the_code_that_names_it() {
    let project = project();
    let square = file("/src/geo/Square.java", SQUARE);
    let moved = project
        .move_to(&square, SQUARE.find("Square").expect("name"), "shapes")
        .expect("move");
    assert_eq!(
        shown(&project, &moved),
        [
            "Use.java:3:geo->shapes",
            "Use.java:5:geo->shapes",
            "Near.java:1:->⏎⏎import shapes.Square;",
            "Square.java:1:geo->shapes",
            "Square.java:1:->⏎⏎import geo.Shape;",
        ]
    );
    assert_eq!(
        moves(&moved),
        [(
            "/src/geo/Square.java".into(),
            "/src/shapes/Square.java".into()
        )]
    );
    assert!(moved.conflicts.is_empty(), "{:?}", moved.conflicts);
}

#[test]
fn moving_is_refused_or_warned_about_when_it_would_break_code() {
    let project = project();
    let shape = file("/src/geo/Shape.java", SHAPE);
    let at = SHAPE.find("Shape").expect("name");
    assert_eq!(
        project.move_to(&shape, at, "geo"),
        Err("java.move.same-package")
    );
    assert_eq!(
        project.move_to(&shape, at, "no way"),
        Err("java.move.invalid-package")
    );
    let clash = project.move_to(&shape, at, "app").expect("move");
    assert_eq!(clash.conflicts[0].key, "java.move.class-exists");

    // Near is not public: Square's package loses it.
    let near = file("/src/geo/Near.java", NEAR);
    let alone = project
        .move_to(&near, NEAR.find("Near").expect("name"), "far")
        .expect("move");
    assert!(
        alone.conflicts.is_empty(),
        "nothing else uses it: {:?}",
        alone.conflicts
    );
}

#[test]
fn a_package_moves_with_its_files_and_the_names_written_with_it() {
    let project = project();
    let square = file("/src/geo/Square.java", SQUARE);
    let Moving::Subject {
        kind,
        name,
        packages,
        ..
    } = project.prepare_move(&square, 9)
    else {
        panic!("the package");
    };
    assert_eq!((kind, name.as_str()), ("package", "geo"));
    assert_eq!(packages, ["app", "geo"]);

    let moved = project.move_to(&square, 9, "com.geo").expect("move");
    assert_eq!(
        shown(&project, &moved),
        [
            "Use.java:2:geo->com.geo",
            "Use.java:3:geo->com.geo",
            "Use.java:5:geo->com.geo",
            "Near.java:1:geo->com.geo",
            "Shape.java:1:geo->com.geo",
            "Square.java:1:geo->com.geo",
        ]
    );
    let mut targets: Vec<String> = moves(&moved).into_iter().map(|(_, to)| to).collect();
    targets.sort();
    assert_eq!(
        targets,
        [
            "/src/com/geo/Near.java",
            "/src/com/geo/Shape.java",
            "/src/com/geo/Square.java"
        ]
    );
    assert_eq!(
        project.move_to(&square, 9, "geo.inner"),
        Err("java.move.into-itself")
    );
}

#[test]
fn renaming_a_package_segment_moves_the_package() {
    let project = project();
    let square = file("/src/geo/Square.java", SQUARE);
    let renamed = project.rename(&square, 9, "shape", false).expect("rename");
    assert_eq!(renamed.edits.len(), 6);
    assert!(
        renamed
            .moved
            .iter()
            .any(|(_, to)| to == &PathBuf::from("/src/shape/Square.java"))
    );
}

#[test]
fn a_folder_names_its_package_in_the_file_s_source_root() {
    let project = project();
    let square = file("/src/geo/Square.java", SQUARE);
    assert_eq!(
        project.package_in(&square, std::path::Path::new("/src/com/shapes")),
        Ok("com.shapes".into())
    );
    assert_eq!(
        project.package_in(&square, std::path::Path::new("/src")),
        Err("java.move.unnamed-target")
    );
    assert_eq!(
        project.package_in(&square, std::path::Path::new("/elsewhere")),
        Err("java.move.outside-sources")
    );
}

#[test]
fn a_folder_that_moves_takes_its_package_along() {
    let project = project();
    let square = file("/src/geo/Square.java", SQUARE);
    let path = |path: &str| PathBuf::from(path);
    let moved = project
        .move_folder(&square, &path("/src/geo"), &path("/src/app/shapes"))
        .expect("move")
        .expect("changes");
    assert_eq!(
        shown(&project, &moved),
        [
            "Use.java:2:geo->app.shapes",
            "Use.java:3:geo->app.shapes",
            "Use.java:5:geo->app.shapes",
            "Near.java:1:geo->app.shapes",
            "Shape.java:1:geo->app.shapes",
            "Square.java:1:geo->app.shapes",
        ]
    );
    assert_eq!(moved.folders, [(path("/src/geo"), path("/src/app/shapes"))]);
    assert_eq!(moved.names, [("geo".into(), "app.shapes".into())]);

    // The source root holds packages and is none, and elsewhere there is no package.
    let none = |from: &str, to: &str| project.move_folder(&square, &path(from), &path(to));
    assert_eq!(none("/src", "/sources"), Ok(None));
    assert_eq!(none("/src/geo", "/docs/geo"), Ok(None));
    assert_eq!(
        none("/src/geo", "/src/my-shapes"),
        Err("java.move.invalid-package")
    );
}
