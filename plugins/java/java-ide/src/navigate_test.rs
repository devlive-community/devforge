use std::path::{Path, PathBuf};
use std::sync::Arc;

use devforge_java_resolve::ClassSet;

use super::{Place, Project, SourceFile};

const BASE: &str = "package p;
public class Base {
  protected int count;
  public void run() {}
  public static Base make() { return new Base(); }
}
";

const HELPER: &str = "package p.util;
public class Helper {
  public void assist(int x) {}
  public void assist(int x, int y) {}
}
";

const MAIN: &str = "package p;
import java.util.List;
import p.util.Helper;
public class Main<T> extends Base {
  private String name;
  Helper helper;
  class Inner { int depth; }
  <E> E pick(List<E> items, T fallback) {
    int total = count;
    Main<T> self = this;
    self.name = name;
    helper.assist(total);
    Base.make().run();
    new Inner().depth = 2;
    Runnable r = new Runnable() { public void run() { System.out.println(total); } };
    run();
    return null;
  }
}
";

fn project() -> Project {
    let mut classes = ClassSet::new();
    for class in [
        "java.lang.Object",
        "java.lang.String",
        "java.lang.Runnable",
        "java.lang.System",
        "java.util.List",
    ] {
        classes.add_class(class);
    }
    let files = [
        ("/src/p/Base.java", BASE),
        ("/src/p/util/Helper.java", HELPER),
        ("/src/p/Main.java", MAIN),
    ]
    .map(|(path, text)| Arc::new(SourceFile::parse(PathBuf::from(path), text.to_string())));
    Project::new(classes, files.to_vec())
}

/// The byte range of `word` in the `nth` (from 0) occurrence of `pattern` in `text`.
fn range(text: &str, pattern: &str, nth: usize, word: &str) -> (usize, usize) {
    let at = text
        .match_indices(pattern)
        .nth(nth)
        .unwrap_or_else(|| panic!("no {pattern} #{nth}"))
        .0;
    let start = at
        + pattern
            .find(word)
            .unwrap_or_else(|| panic!("{word} in {pattern}"));
    (start, start + word.len())
}

fn place(path: &str, text: &str, pattern: &str, word: &str) -> Place {
    let (start, end) = range(text, pattern, 0, word);
    Place {
        path: PathBuf::from(path),
        start,
        end,
    }
}

/// Where `word` of the `nth` `pattern` in Main.java goes.
fn go(project: &Project, pattern: &str, nth: usize, word: &str) -> Vec<Place> {
    let file = project.file(Path::new("/src/p/Main.java")).expect("main");
    let (start, end) = range(MAIN, pattern, nth, word);
    let from_start = project.declaration(file, start);
    // Anywhere in the word, and right after it, is the same.
    assert_eq!(
        project.declaration(file, end),
        from_start,
        "{pattern}: {word}"
    );
    from_start
}

#[test]
fn names_in_bodies_go_to_their_variables_fields_and_methods() {
    let project = project();
    let main = |pattern: &str, word: &str| place("/src/p/Main.java", MAIN, pattern, word);
    let total = main("int total", "total");
    assert_eq!(
        go(&project, "assist(total)", 0, "total"),
        std::slice::from_ref(&total)
    );
    assert_eq!(
        go(&project, "println(total)", 0, "total"),
        [total],
        "a local an anonymous class captures"
    );
    assert_eq!(
        go(&project, "= count;", 0, "count"),
        [place("/src/p/Base.java", BASE, "int count", "count")],
        "an inherited field"
    );
    let name = main("String name", "name");
    assert_eq!(
        go(&project, "self.name", 0, "name"),
        std::slice::from_ref(&name)
    );
    assert_eq!(go(&project, "= name;", 0, "name"), [name]);
    assert_eq!(
        go(&project, "self.name", 0, "self"),
        [main("Main<T> self", "self")]
    );
    assert_eq!(
        go(&project, "helper.assist", 0, "assist"),
        [place(
            "/src/p/util/Helper.java",
            HELPER,
            "void assist(int x)",
            "assist"
        )],
        "the overload that takes one argument"
    );
    assert_eq!(
        go(&project, "helper.assist", 0, "helper"),
        [main("Helper helper", "helper")]
    );
    let base = |pattern: &str, word: &str| place("/src/p/Base.java", BASE, pattern, word);
    assert_eq!(
        go(&project, "Base.make()", 0, "Base"),
        [base("class Base", "Base")]
    );
    assert_eq!(
        go(&project, "Base.make()", 0, "make"),
        [base("Base make()", "make")]
    );
    assert_eq!(
        go(&project, "make().run()", 0, "run"),
        [base("void run()", "run")],
        "a call's receiver typed by the method it calls"
    );
    assert_eq!(
        go(&project, "    run();", 0, "run"),
        [base("void run()", "run")],
        "an inherited method"
    );
    assert_eq!(
        go(&project, "new Inner().depth", 0, "depth"),
        [main("int depth", "depth")]
    );
    assert!(
        go(&project, "System.out", 0, "System").is_empty(),
        "the JDK has no sources here"
    );
    assert!(go(&project, "System.out", 0, "out").is_empty());
}

#[test]
fn types_and_type_parameters_go_to_their_declarations() {
    let project = project();
    let main = |pattern: &str, word: &str| place("/src/p/Main.java", MAIN, pattern, word);
    let helper = place("/src/p/util/Helper.java", HELPER, "class Helper", "Helper");
    assert_eq!(
        go(&project, "import p.util.Helper", 0, "Helper"),
        std::slice::from_ref(&helper)
    );
    assert_eq!(go(&project, "  Helper helper", 0, "Helper"), [helper]);
    assert_eq!(
        go(&project, "extends Base", 0, "Base"),
        [place("/src/p/Base.java", BASE, "class Base", "Base")]
    );
    assert_eq!(
        go(&project, "new Inner()", 0, "Inner"),
        [main("class Inner", "Inner")]
    );
    assert_eq!(
        go(&project, "List<E> items", 0, "E"),
        [main("<E> E pick", "E")],
        "a method's type parameter"
    );
    assert_eq!(
        go(&project, "T fallback", 0, "T"),
        [main("Main<T> extends", "T")],
        "a class's type parameter"
    );
    assert!(go(&project, "import java.util.List", 0, "List").is_empty());
    assert!(go(&project, "String name", 0, "String").is_empty());
    // A declaration's own name, and what is no name, go nowhere.
    let file = project.file(Path::new("/src/p/Main.java")).expect("main");
    assert!(go(&project, "String name", 0, "name").is_empty());
    let (keyword, _) = range(MAIN, "return null", 0, "return");
    assert!(project.declaration(file, keyword + 1).is_empty());
    assert!(project.declaration(file, MAIN.len() + 10).is_empty());
}

#[test]
fn the_file_asked_about_may_be_newer_than_the_project() {
    let project = project();
    let edited = MAIN.replace("int total = count;", "int sum = count; int total = sum;");
    let file = SourceFile::parse(PathBuf::from("/src/p/Main.java"), edited.clone());
    let (start, _) = range(&edited, "= sum;", 0, "sum");
    let (decl, end) = range(&edited, "int sum", 0, "sum");
    assert_eq!(
        project.declaration(&file, start),
        [Place {
            path: PathBuf::from("/src/p/Main.java"),
            start: decl,
            end,
        }]
    );
}

const SHAPES: &str = "package s;
public interface Shape { double area(); static Shape none() { return null; } }
abstract class Polygon implements Shape { abstract int sides(); }
class Square extends Polygon {
  public double area() { return 1; }
  int sides() { return 4; }
  Square twice() { return this; }
}
class Circle implements Shape { public double area() { return 3; } }
class Box<T> {
  T item;
  Shape shape;
  Square[] all;
  void use(Shape s, int n) {
    s.area();
    Square q = new Square();
    q.twice();
    item.hashCode();
    Shape.none();
  }
}
";

fn shapes() -> Project {
    let mut classes = ClassSet::new();
    classes.add_class("java.lang.Object");
    let file = Arc::new(SourceFile::parse(
        PathBuf::from("/src/s/Shape.java"),
        SHAPES.to_string(),
    ));
    Project::new(classes, vec![file])
}

/// What `ask` finds for `word` of the `nth` `pattern` of Shape.java, as `(line, word)`s.
fn ask(
    project: &Project,
    ask: fn(&Project, &SourceFile, usize) -> Vec<Place>,
    pattern: &str,
    nth: usize,
    word: &str,
) -> Vec<(usize, String)> {
    let file = project
        .file(Path::new("/src/s/Shape.java"))
        .expect("shapes");
    let (start, _) = range(SHAPES, pattern, nth, word);
    let mut found: Vec<(usize, String)> = ask(project, file, start)
        .iter()
        .map(|p| {
            let line = SHAPES[..p.start].matches('\n').count() + 1;
            (line, SHAPES[p.start..p.end].to_string())
        })
        .collect();
    found.sort();
    found
}

fn at(found: &[(usize, &str)]) -> Vec<(usize, String)> {
    found.iter().map(|(l, w)| (*l, (*w).to_string())).collect()
}

#[test]
fn types_and_methods_go_to_what_implements_them() {
    let project = shapes();
    let implementations = Project::implementations;
    let all = at(&[(3, "Polygon"), (4, "Square"), (9, "Circle")]);
    assert_eq!(
        ask(&project, implementations, "interface Shape", 0, "Shape"),
        all
    );
    assert_eq!(
        ask(&project, implementations, "use(Shape", 0, "Shape"),
        all,
        "from a use"
    );
    assert_eq!(
        ask(
            &project,
            implementations,
            "abstract class Polygon",
            0,
            "Polygon"
        ),
        at(&[(4, "Square")])
    );

    let areas = at(&[(5, "area"), (9, "area")]);
    assert_eq!(
        ask(&project, implementations, "double area()", 0, "area"),
        areas
    );
    assert_eq!(
        ask(&project, implementations, "s.area()", 0, "area"),
        areas,
        "from a call"
    );
    assert_eq!(
        ask(&project, implementations, "abstract int sides", 0, "sides"),
        at(&[(6, "sides")])
    );
    assert!(ask(&project, implementations, "static Shape none", 0, "none").is_empty());
    assert!(ask(&project, implementations, "Square twice", 0, "twice").is_empty());
    assert!(ask(&project, implementations, "int n", 0, "n").is_empty());
}

#[test]
fn names_go_to_the_declaration_of_their_type() {
    let project = shapes();
    let types = Project::type_declaration;
    let shape = at(&[(2, "Shape")]);
    let square = at(&[(4, "Square")]);
    assert_eq!(
        ask(&project, types, "s.area", 0, "s"),
        shape,
        "a parameter, used"
    );
    assert_eq!(
        ask(&project, types, "Shape s,", 0, "s"),
        shape,
        "a parameter, declared"
    );
    assert_eq!(
        ask(&project, types, "Shape shape", 0, "shape"),
        shape,
        "a field"
    );
    assert_eq!(ask(&project, types, "q.twice", 0, "q"), square, "a local");
    assert_eq!(
        ask(&project, types, "q.twice", 0, "twice"),
        square,
        "what a method returns"
    );
    assert_eq!(
        ask(&project, types, "Square[] all", 0, "all"),
        square,
        "an array's element"
    );
    assert_eq!(
        ask(&project, types, "item.hashCode", 0, "item"),
        at(&[(10, "T")]),
        "a type variable"
    );
    assert_eq!(
        ask(&project, types, "class Circle", 0, "Circle"),
        at(&[(9, "Circle")])
    );
    assert!(
        ask(&project, types, "int n", 0, "n").is_empty(),
        "a primitive"
    );
    assert!(ask(&project, types, "double area()", 0, "area").is_empty());
}
