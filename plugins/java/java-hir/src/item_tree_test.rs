use devforge_java_stubs::{Modifiers, TypeKind};

use super::ItemTree;

const TEXT: &str = "package demo;\n\
    import java.util.*;\n\
    import static java.lang.Math.max;\n\
    /** A shape. */\n\
    public sealed interface Shape permits Circle {}\n\
    record Circle(double radius) implements Shape {\n\
      static final int SIDES = 0;\n\
      Circle {\n\
        if (radius < 0) throw new IllegalArgumentException();\n\
      }\n\
      double area() { return Math.PI * radius * radius; }\n\
      enum Unit { CM, INCH }\n\
    }\n";

#[test]
fn a_file_lowers_to_its_declarations() {
    let (tree, map) = ItemTree::parse(TEXT, "Shape");
    assert_eq!(tree.package.as_deref(), Some("demo"));
    let imports: Vec<(&str, bool, bool)> = tree
        .imports
        .iter()
        .map(|i| (i.name.as_str(), i.is_static, i.on_demand))
        .collect();
    assert_eq!(
        imports,
        [
            ("java.util", false, true),
            ("java.lang.Math.max", true, false)
        ]
    );
    let names: Vec<String> = tree
        .types()
        .map(|(id, _)| tree.qualified_name(id))
        .collect();
    assert_eq!(names, ["Shape", "Circle", "Circle.Unit"]);
    let circle = tree.top_level[1];
    let record = &tree[circle];
    assert_eq!(record.kind, TypeKind::Record);
    assert_eq!(tree[record.components[0]].name, "radius");
    assert_eq!(tree[record.fields[0]].name, "SIDES");
    let methods: Vec<&str> = record
        .methods
        .iter()
        .map(|&m| tree[m].name.as_str())
        .collect();
    assert!(methods.contains(&"area"), "{methods:?}");
    let unit = record.types[0];
    assert_eq!(tree[unit].outer, Some(circle));
    let constants: Vec<&str> = tree[unit]
        .fields
        .iter()
        .filter(|&&f| tree[f].modifiers.has(Modifiers::ENUM_CONSTANT))
        .map(|&f| tree[f].name.as_str())
        .collect();
    assert_eq!(constants, ["CM", "INCH"]);
    // Every item names its declaration.
    for (_, ty) in tree.types() {
        let (kind, _) = map.get(ty.ast.expect("type ast")).expect("in the map");
        assert!(kind.raw() > 0);
    }
    let area = record
        .methods
        .iter()
        .find(|&&m| tree[m].name == "area")
        .copied()
        .expect("area");
    let root = devforge_java_parser::parse(TEXT).syntax();
    let node = map.node(&root, tree[area].ast.expect("ast")).expect("node");
    assert!(node.text().to_string().starts_with("double area()"));
}

#[test]
fn editing_bodies_leaves_the_tree_and_its_ids_the_same() {
    let edited = TEXT
        .replace(
            "if (radius < 0) throw new IllegalArgumentException();",
            "if (radius < 0) {\n  class Check {}\n  throw new IllegalArgumentException(\"radius\");\n}",
        )
        .replace("return Math.PI * radius * radius;", "double r2 = radius * radius;\n return Math.PI * r2;");
    let (before, before_map) = ItemTree::parse(TEXT, "Shape");
    let (after, after_map) = ItemTree::parse(&edited, "Shape");
    assert_eq!(before, after, "bodies are not part of the tree");
    assert_eq!(before_map.len(), after_map.len());
    assert_ne!(before_map, after_map, "the declarations moved in the text");

    let declared = TEXT.replace(
        "double area()",
        "double perimeter() { return 0; }\n double area()",
    );
    let (changed, _) = ItemTree::parse(&declared, "Shape");
    assert_ne!(before, changed, "a new member is part of it");
}

#[test]
fn top_level_members_make_the_files_class_and_broken_files_still_lower() {
    let (tree, _) = ItemTree::parse(
        "void main() { System.out.println(1); }\nclass Helper {}",
        "Hello",
    );
    let file_class = tree.top_level[0];
    assert_eq!(tree[file_class].name, "Hello");
    assert_eq!(tree[file_class].ast, None);
    assert_eq!(tree[tree[file_class].types[0]].name, "Helper");

    let (broken, _) = ItemTree::parse("class A { void m( { } int x; class", "A");
    assert_eq!(broken[broken.top_level[0]].name, "A");
}
