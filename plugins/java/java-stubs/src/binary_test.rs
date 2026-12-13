use std::collections::HashMap;

use crate::*;

macro_rules! classes {
    ($($name:literal),* $(,)?) => {
        HashMap::from([$((
            $name,
            include_bytes!(concat!("../fixtures/classes/", $name, ".class")).as_slice(),
        )),*])
    };
}

fn fixtures() -> HashMap<&'static str, &'static [u8]> {
    classes!(
        "demo/Outer",
        "demo/Outer$1",
        "demo/Outer$1Local",
        "demo/Outer$Inner",
        "demo/Outer$Kind",
        "demo/Outer$Leaf",
        "demo/Outer$Nested",
        "demo/Outer$Point",
        "demo/Outer$Sealed",
        "demo/Outer$Shape",
        "demo/Outer$Tag",
        "demo/package-info",
        "module-info",
    )
}

fn stub_of(name: &str) -> Option<FileStub> {
    let classes = fixtures();
    let mut nested = |internal: &str| classes.get(internal).map(|b| b.to_vec());
    binary_stub(classes[name], &mut nested).expect("reads")
}

fn outer() -> FileStub {
    stub_of("demo/Outer").expect("top-level")
}

fn find<'a>(stub: &'a FileStub, name: &str) -> &'a TypeStub {
    stub.all_types()
        .into_iter()
        .find(|(n, _)| n == name)
        .map(|(_, t)| t)
        .unwrap_or_else(|| panic!("no type {name}"))
}

fn methods<'a>(ty: &'a TypeStub, name: &str) -> Vec<&'a MethodStub> {
    ty.methods.iter().filter(|m| m.name == name).collect()
}

fn class(name: &str) -> TypeRef {
    TypeRef::Class(ClassRef::named(name))
}

#[test]
fn a_top_level_class_gives_a_stub_with_its_member_types() {
    let stub = outer();
    assert!(stub.binary);
    assert_eq!(stub.package.as_deref(), Some("demo"));
    let names: Vec<String> = stub.all_types().into_iter().map(|(n, _)| n).collect();
    for name in [
        "demo.Outer.Inner",
        "demo.Outer.Nested",
        "demo.Outer.Kind",
        "demo.Outer.Point",
        "demo.Outer.Shape",
        "demo.Outer.Sealed",
        "demo.Outer.Leaf",
        "demo.Outer.Tag",
    ] {
        assert!(names.contains(&name.to_string()), "{name} in {names:?}");
    }
    assert!(
        !names
            .iter()
            .any(|n| n.contains("Local") || n.ends_with('1'))
    );
    for nested in ["demo/Outer$1", "demo/Outer$1Local", "demo/Outer$Inner"] {
        assert_eq!(stub_of(nested), None, "{nested} is part of Outer");
    }

    let outer = find(&stub, "demo.Outer");
    assert!(
        outer
            .modifiers
            .has(Modifiers::PUBLIC | Modifiers::DEPRECATED)
    );
    assert_eq!(outer.type_parameters[0].name, "T");
    assert_eq!(
        outer.type_parameters[0].bounds[0],
        TypeRef::Class(ClassRef {
            name: "java.lang.Comparable".into(),
            arguments: vec![TypeArgument::Type(TypeRef::Variable("T".into()))],
            outer: None,
        })
    );
    assert_eq!(outer.extends, [class("java.lang.Object")]);
    assert_eq!(outer.annotations[0].name, "java.lang.Deprecated");

    let kinds: Vec<(String, TypeKind)> = stub
        .all_types()
        .into_iter()
        .map(|(n, t)| (n, t.kind))
        .collect();
    for (name, kind) in [
        ("demo.Outer.Kind", TypeKind::Enum),
        ("demo.Outer.Point", TypeKind::Record),
        ("demo.Outer.Shape", TypeKind::Interface),
        ("demo.Outer.Tag", TypeKind::Annotation),
    ] {
        assert!(kinds.contains(&(name.to_string(), kind)), "{name}");
    }
    let sealed = find(&stub, "demo.Outer.Sealed");
    assert!(sealed.modifiers.has(Modifiers::SEALED));
    assert_eq!(sealed.permits, [class("demo.Outer$Leaf")]);
    assert!(
        find(&stub, "demo.Outer.Nested")
            .modifiers
            .has(Modifiers::STATIC)
    );
}

#[test]
fn members_read_without_what_the_compiler_added() {
    let stub = outer();
    let outer = find(&stub, "demo.Outer");
    let compare = methods(outer, "compareTo");
    assert_eq!(compare.len(), 1, "the bridge is left out");
    assert!(
        !outer
            .methods
            .iter()
            .any(|m| m.name.starts_with("lambda$") || m.name == "<clinit>")
    );
    let of = methods(outer, "of")[0];
    assert!(of.modifiers.has(Modifiers::STATIC | Modifiers::VARARGS));
    assert_eq!(of.throws, [class("java.io.IOException")]);
    assert_eq!(
        of.parameters[1].ty,
        TypeRef::Array(Box::new(TypeRef::Variable("E".into())))
    );
    assert!(of.parameters[0].modifiers.has(Modifiers::FINAL));

    let inner = find(&stub, "demo.Outer.Inner");
    let constructor = methods(inner, "Inner")[0];
    assert!(constructor.modifiers.has(Modifiers::CONSTRUCTOR));
    let names: Vec<Option<&str>> = constructor
        .parameters
        .iter()
        .map(|p| p.name.as_deref())
        .collect();
    assert_eq!(names, [Some("first")], "the outer instance is dropped");
    let TypeRef::Class(entry) = &inner.fields[0].ty else {
        panic!("a class type");
    };
    assert_eq!(entry.name, "java.util.Map$Entry");

    let kind = find(&stub, "demo.Outer.Kind");
    let constructor = methods(kind, "Kind")[0];
    assert!(
        constructor.parameters.is_empty(),
        "name and ordinal are dropped"
    );
    let constants: Vec<&str> = kind
        .fields
        .iter()
        .filter(|f| f.modifiers.has(Modifiers::ENUM_CONSTANT))
        .map(|f| f.name.as_str())
        .collect();
    assert_eq!(constants, ["ROUND", "ANGULAR"]);
    assert!(!kind.fields.iter().any(|f| f.name == "$VALUES"));

    let shape = find(&stub, "demo.Outer.Shape");
    assert!(methods(shape, "label")[0].modifiers.has(Modifiers::DEFAULT));
    assert!(methods(shape, "area")[0].modifiers.has(Modifiers::ABSTRACT));
    assert!(!methods(shape, "unit")[0].modifiers.has(Modifiers::DEFAULT));

    let point = find(&stub, "demo.Outer.Point");
    let components: Vec<(&str, &TypeRef)> = point
        .components
        .iter()
        .map(|c| (c.name.as_str(), &c.ty))
        .collect();
    assert_eq!(components[1].0, "ys");
    assert_eq!(
        components[1].1,
        &TypeRef::Array(Box::new(TypeRef::Primitive(Primitive::Int)))
    );
}

#[test]
fn constants_and_annotation_values_are_java_literals() {
    let stub = outer();
    let outer = find(&stub, "demo.Outer");
    let initializer = |name: &str| {
        outer
            .fields
            .iter()
            .find(|f| f.name == name)
            .and_then(|f| f.initializer.clone())
    };
    assert_eq!(initializer("SIZE").as_deref(), Some("42"));
    assert_eq!(initializer("BIG").as_deref(), Some("1099511627776L"));
    assert_eq!(initializer("NAME").as_deref(), Some("\"a\\\"b\\n\""));
    assert_eq!(initializer("LETTER").as_deref(), Some("'x'"));
    assert_eq!(initializer("FLAG").as_deref(), Some("true"));
    assert_eq!(initializer("HALF").as_deref(), Some("0.5"));
    assert_eq!(initializer("table"), None);

    let tag = find(&stub, "demo.Outer.Tag");
    let default = |name: &str| {
        methods(tag, name)[0]
            .default_value
            .clone()
            .expect("a default")
    };
    assert_eq!(
        default("value"),
        AnnotationValue::Literal("\"none\"".into())
    );
    assert_eq!(
        default("numbers"),
        AnnotationValue::Array(vec![
            AnnotationValue::Literal("1".into()),
            AnnotationValue::Literal("-2".into()),
        ])
    );
    assert_eq!(
        default("type"),
        AnnotationValue::Class(class("java.lang.Object"))
    );
    assert_eq!(
        default("kind"),
        AnnotationValue::Enum(ClassRef::named("demo.Outer$Kind"), "ROUND".into())
    );
}

#[test]
fn a_source_and_its_class_files_declare_the_same_names() {
    let source = parse_stub(include_str!("../fixtures/src/demo/Outer.java"), "Outer");
    let binary = outer();
    let binary_types: HashMap<String, &TypeStub> = binary.all_types().into_iter().collect();
    for (name, from_source) in source.all_types() {
        let from_binary = binary_types
            .get(&name)
            .unwrap_or_else(|| panic!("{name} missing from the class files"));
        assert_eq!(from_source.kind, from_binary.kind, "{name}");
        for field in &from_source.fields {
            let other = from_binary
                .fields
                .iter()
                .find(|f| f.name == field.name)
                .unwrap_or_else(|| panic!("{name}.{}", field.name));
            if field.initializer.is_some() && other.initializer.is_some() {
                assert_eq!(
                    field.initializer, other.initializer,
                    "{name}.{}",
                    field.name
                );
            }
        }
        for method in &from_source.methods {
            let other = from_binary
                .methods
                .iter()
                .find(|m| m.name == method.name && m.parameters.len() == method.parameters.len())
                .unwrap_or_else(|| panic!("{name}.{}", method.name));
            let names = |m: &MethodStub| -> Vec<Option<String>> {
                m.parameters.iter().map(|p| p.name.clone()).collect()
            };
            assert_eq!(names(method), names(other), "{name}.{}", method.name);
        }
        let components =
            |t: &TypeStub| -> Vec<String> { t.components.iter().map(|c| c.name.clone()).collect() };
        assert_eq!(components(from_source), components(from_binary), "{name}");
    }
}

#[test]
fn module_and_package_descriptors_give_stubs() {
    let module = stub_of("module-info")
        .expect("a module")
        .module
        .expect("module");
    assert_eq!(module.name, "demo");
    assert_eq!(
        module.requires,
        [RequiresStub {
            module: "java.logging".into(),
            transitive: true,
            is_static: false
        }],
        "the mandated java.base is left out"
    );
    assert_eq!(module.exports[0].package, "demo");

    let package = stub_of("demo/package-info").expect("a package");
    assert!(package.types.is_empty());
    assert_eq!(package.package_annotations[0].name, "java.lang.Deprecated");
}

#[test]
fn member_classes_not_at_hand_are_left_out() {
    let classes = fixtures();
    let mut none = |_: &str| None;
    let stub = binary_stub(classes["demo/Outer"], &mut none)
        .expect("reads")
        .expect("top-level");
    assert!(stub.types[0].types.is_empty());
    let error = binary_stub(b"not a class", &mut none).expect_err("not a class");
    assert_eq!(error.code(), "classfile.malformed");
}

#[test]
fn literals_escape_what_java_escapes() {
    use devforge_jvm_api::classfile::ConstantValue;
    let text = |v: ConstantValue, kind: Option<u8>| binary::literal(&v, kind);
    assert_eq!(
        text(ConstantValue::String("é\t\\\u{1}".into()), None),
        "\"\\u00e9\\t\\\\\\u0001\""
    );
    assert_eq!(text(ConstantValue::Integer(39), Some(b'C')), "'\\''");
    assert_eq!(text(ConstantValue::Integer(0), Some(b'Z')), "false");
    assert_eq!(text(ConstantValue::Integer(-7), Some(b'B')), "-7");
    assert_eq!(text(ConstantValue::Float(1.5), None), "1.5f");
    assert_eq!(text(ConstantValue::Float(f32::NAN), None), "0.0f / 0.0f");
    assert_eq!(
        text(ConstantValue::Double(f64::NEG_INFINITY), None),
        "-1.0 / 0.0"
    );
    assert_eq!(text(ConstantValue::Double(1e300), None), "1e300");
    assert_eq!(
        text(ConstantValue::Long(i64::MIN), None),
        "-9223372036854775808L"
    );
}
