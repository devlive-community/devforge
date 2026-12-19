use std::path::PathBuf;
use std::sync::Arc;

use devforge_java_resolve::ClassSet;

use super::type_like;
use crate::{NewParameter, NewSignature, Project, Rename, Signing, SourceFile};

const SHAPE: &str = "package geo;
public class Shape {
    public double scale(double factor, int times) {
        return factor * times;
    }

    void log(String... words) {}

    void use() {
        double a = scale(2.0, 3);
        log(\"a\", \"b\");
        log();
    }
}
";

const SQUARE: &str = "package geo;
class Square extends Shape {
    @Override
    public double scale(double factor, int times) {
        return super.scale(factor, times) + 1;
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
    ]
    .map(|(path, text)| Arc::new(SourceFile::parse(PathBuf::from(path), text.to_string())));
    Project::new(classes, files.to_vec())
}

fn shape() -> SourceFile {
    SourceFile::parse(PathBuf::from("/src/geo/Shape.java"), SHAPE.to_string())
}

fn applied(rename: &Rename) -> (String, String) {
    let mut texts = [SHAPE.to_string(), SQUARE.to_string()];
    for edit in rename.edits.iter().rev() {
        let index = usize::from(edit.path.ends_with("Square.java"));
        let text = &mut texts[index];
        assert_eq!(&text[edit.start..edit.end], edit.old);
        text.replace_range(edit.start..edit.end, &edit.text);
    }
    let [shape, square] = texts;
    (shape, square)
}

fn kept(name: &str, ty: &str, from: usize) -> NewParameter {
    NewParameter {
        name: name.to_string(),
        type_name: ty.to_string(),
        from: Some(from),
        default: String::new(),
    }
}

fn added(name: &str, ty: &str, default: &str) -> NewParameter {
    NewParameter {
        name: name.to_string(),
        type_name: ty.to_string(),
        from: None,
        default: default.to_string(),
    }
}

fn change(at: &str, new: NewSignature) -> Result<Rename, &'static str> {
    let offset = SHAPE.find(at).expect("at");
    project().change_signature(&shape(), offset, &new)
}

#[test]
fn the_signature_is_read_with_its_family() {
    let offset = SHAPE.find("scale(2.0").expect("call");
    let Signing::Method(signature) = project().prepare_signature(&shape(), offset) else {
        panic!("a method");
    };
    assert_eq!(signature.name, "scale");
    assert_eq!(signature.return_type, "double");
    let parameters: Vec<(&str, &str)> = signature
        .parameters
        .iter()
        .map(|p| (p.name.as_str(), p.type_name.as_str()))
        .collect();
    assert_eq!(parameters, [("factor", "double"), ("times", "int")]);
    assert_eq!(signature.methods, 2);
}

#[test]
fn parameters_are_reordered_renamed_and_added_in_every_declaration_and_call() {
    let rename = change(
        "scale(double",
        NewSignature {
            name: "resize".to_string(),
            return_type: "double".to_string(),
            parameters: vec![
                kept("count", "int", 1),
                kept("factor", "double", 0),
                added("round", "boolean", "false"),
            ],
        },
    )
    .expect("changed");
    assert!(rename.conflicts.is_empty(), "{:?}", rename.conflicts);
    let (shape, square) = applied(&rename);
    assert!(shape.contains(
        "public double resize(int count, double factor, boolean round) {\n        return factor * count;"
    ));
    assert!(shape.contains("double a = resize(3, 2.0, false);"));
    assert!(square.contains("public double resize(int count, double factor, boolean round) {"));
    assert!(square.contains("return super.resize(count, factor, false) + 1;"));
}

#[test]
fn a_removed_parameter_still_used_is_an_error_and_a_retyped_return_is_written() {
    let rename = change(
        "scale(double",
        NewSignature {
            name: "scale".to_string(),
            return_type: "float".to_string(),
            parameters: vec![kept("factor", "double", 0)],
        },
    )
    .expect("changed");
    assert_eq!(rename.conflicts[0].key, "java.signature.removed-used");
    let (shape, _) = applied(&rename);
    assert!(shape.contains("public float scale(double factor) {"));
    assert!(shape.contains("double a = scale(2.0);"));
}

#[test]
fn a_new_parameter_without_a_default_is_an_error_where_it_is_called() {
    let rename = change(
        "scale(double",
        NewSignature {
            name: "scale".to_string(),
            return_type: "double".to_string(),
            parameters: vec![
                kept("factor", "double", 0),
                kept("times", "int", 1),
                added("unit", "String", " "),
            ],
        },
    )
    .expect("changed");
    assert!(
        rename
            .conflicts
            .iter()
            .any(|c| c.key == "java.signature.default-missing")
    );
}

#[test]
fn varargs_take_every_argument_from_their_place() {
    let rename = change(
        "log(String",
        NewSignature {
            name: "log".to_string(),
            return_type: "void".to_string(),
            parameters: vec![added("level", "int", "1"), kept("words", "String...", 0)],
        },
    )
    .expect("changed");
    let (shape, _) = applied(&rename);
    assert!(shape.contains("void log(int level, String... words) {}"));
    assert!(shape.contains("log(1, \"a\", \"b\");"));
    assert!(shape.contains("log(1);"));
}

#[test]
fn what_cannot_be_a_signature_is_refused() {
    let base = |parameters| NewSignature {
        name: "scale".to_string(),
        return_type: "double".to_string(),
        parameters,
    };
    assert_eq!(
        change(
            "scale(double",
            base(vec![kept("a", "int", 1), kept("a", "double", 0)])
        )
        .map(|_| ()),
        Err("java.signature.duplicate")
    );
    assert_eq!(
        change(
            "log(String",
            NewSignature {
                name: "log".to_string(),
                return_type: "void".to_string(),
                parameters: vec![kept("words", "String...", 0), added("n", "int", "1")],
            }
        )
        .map(|_| ()),
        Err("java.signature.varargs-last")
    );
    assert_eq!(
        change("scale(double", base(vec![kept("x", "in t(", 0)])).map(|_| ()),
        Err("java.signature.invalid-type")
    );
    assert!(type_like("Map<String, List<Integer>>"));
    assert!(!type_like("List<String"));
}
