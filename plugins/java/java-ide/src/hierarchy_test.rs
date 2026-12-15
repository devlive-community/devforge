use std::path::PathBuf;
use std::sync::Arc;

use devforge_java_resolve::ClassSet;

use crate::{HierarchyNode, Project, SourceFile};

const SHAPE: &str = "package geo;
public interface Shape {
    double area();
}
";

const SQUARE: &str = "package geo;
public class Square implements Shape {
    double side;
    Square(double side) { this.side = side; }
    public double area() { return side * side; }
    static double total(Shape[] shapes) {
        double sum = 0;
        for (Shape s : shapes) sum += s.area();
        return sum;
    }
}
";

const CUBE: &str = "package geo;
class Cube extends Square {
    Cube(double side) { super(side); }
    double volume() { return area() * side + Square.total(null); }
    static Square make() { return new Square(1); }
    double count(int n) { return n == 0 ? 0 : count(n - 1); }
}
";

fn project() -> Project {
    let mut classes = ClassSet::new();
    classes.add_class("java.lang.Object");
    let files = [
        ("/src/geo/Shape.java", SHAPE),
        ("/src/geo/Square.java", SQUARE),
        ("/src/geo/Cube.java", CUBE),
    ]
    .map(|(path, text)| Arc::new(SourceFile::parse(PathBuf::from(path), text.to_string())));
    Project::new(classes, files.to_vec())
}

fn at(project: &Project, path: &str, word: &str, nth: usize) -> (Arc<SourceFile>, usize) {
    let file = project.file(&PathBuf::from(path)).expect("file").clone();
    let offset = file.text.match_indices(word).nth(nth).expect("word").0;
    (file, offset)
}

/// Each node as `name kind detail`, and its calls as the lines they are on.
fn shown(project: &Project, nodes: &[HierarchyNode]) -> Vec<String> {
    nodes
        .iter()
        .map(|n| {
            let mut text = format!(
                "{} {} {}",
                n.name,
                n.kind,
                n.detail.clone().unwrap_or_default()
            );
            for call in &n.calls {
                let file = project.file(&call.path).expect("file");
                let line = file.text[..call.start].matches('\n').count() + 1;
                text.push_str(&format!(" @{line}"));
            }
            text
        })
        .collect()
}

#[test]
fn a_type_hierarchy_goes_up_to_the_supertypes_and_down_to_the_subtypes() {
    let project = project();
    let (file, offset) = at(&project, "/src/geo/Square.java", "Square", 0);
    let top = project.type_hierarchy(&file, offset);
    assert_eq!(shown(&project, &top), ["Square class geo"]);
    assert_eq!(
        top[0].path.as_deref(),
        Some(std::path::Path::new("/src/geo/Square.java"))
    );
    let up = project.hierarchy_children(&top[0], "supertypes");
    assert_eq!(
        shown(&project, &up),
        ["Object class java.lang", "Shape interface geo"]
    );
    assert_eq!(up[0].path, None, "not in the sources");
    let down = project.hierarchy_children(&top[0], "subtypes");
    assert_eq!(shown(&project, &down), ["Cube class geo"]);
    assert!(project.hierarchy_children(&down[0], "subtypes").is_empty());

    // From inside a method, from a use of the type.
    let (file, offset) = at(&project, "/src/geo/Square.java", "side * side", 0);
    assert_eq!(
        shown(&project, &project.type_hierarchy(&file, offset)),
        ["Square class geo"]
    );
    let (file, offset) = at(&project, "/src/geo/Cube.java", "Square", 0);
    assert_eq!(
        shown(&project, &project.type_hierarchy(&file, offset)),
        ["Square class geo"]
    );
}

#[test]
fn a_call_hierarchy_lists_callers_with_their_calls_and_callees() {
    let project = project();
    let (file, offset) = at(&project, "/src/geo/Square.java", "area", 0);
    let top = project.call_hierarchy(&file, offset);
    assert_eq!(shown(&project, &top), ["area() method Square"]);
    let callers = project.hierarchy_children(&top[0], "incoming");
    assert_eq!(shown(&project, &callers), ["volume() method Cube @4"]);

    let (file, offset) = at(&project, "/src/geo/Cube.java", "volume", 0);
    let volume = project.call_hierarchy(&file, offset);
    let callees = project.hierarchy_children(&volume[0], "outgoing");
    assert_eq!(
        shown(&project, &callees),
        ["area() method Square @4", "total(Shape[]) method Square @4"]
    );
    assert!(
        project
            .hierarchy_children(&volume[0], "subtypes")
            .is_empty()
    );
}

#[test]
fn constructors_and_recursion_are_in_call_hierarchies() {
    let project = project();
    // From inside the body: the constructor the offset is in.
    let (file, offset) = at(&project, "/src/geo/Square.java", "this.side", 0);
    let top = project.call_hierarchy(&file, offset);
    assert_eq!(shown(&project, &top), ["Square(double) constructor Square"]);
    let callers = project.hierarchy_children(&top[0], "incoming");
    assert_eq!(
        shown(&project, &callers),
        ["Cube(double) constructor Cube @3", "make() method Cube @5"]
    );
    let (file, offset) = at(&project, "/src/geo/Cube.java", "make", 0);
    let make = project.call_hierarchy(&file, offset);
    assert_eq!(
        shown(&project, &project.hierarchy_children(&make[0], "outgoing")),
        ["Square(double) constructor Square @5"]
    );

    let (file, offset) = at(&project, "/src/geo/Cube.java", "count", 0);
    let count = project.call_hierarchy(&file, offset);
    assert_eq!(
        shown(&project, &project.hierarchy_children(&count[0], "incoming")),
        ["count(int) method Cube @6"]
    );
    // The node comes back the way the editor sends it.
    let again: HierarchyNode =
        serde_json::from_value(serde_json::to_value(&count[0]).expect("json")).expect("node");
    assert_eq!(project.hierarchy_children(&again, "outgoing").len(), 1);
}
