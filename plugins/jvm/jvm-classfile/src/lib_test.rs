//! The fixtures are compiled from `fixtures/src` with
//! `javac -parameters --release 25 -d ../classes module-info.java demo/*.java shapes/*.java`.

use super::*;

macro_rules! fixture {
    ($path:literal) => {
        ClassFile::parse(include_bytes!(concat!("../fixtures/classes/", $path))).expect($path)
    };
}

fn method<'a>(class: &'a ClassFile, name: &str) -> &'a Member {
    class
        .methods
        .iter()
        .find(|m| m.name == name)
        .unwrap_or_else(|| panic!("no method {name}"))
}

fn field<'a>(class: &'a ClassFile, name: &str) -> &'a Member {
    class
        .fields
        .iter()
        .find(|m| m.name == name)
        .unwrap_or_else(|| panic!("no field {name}"))
}

fn class(name: &str) -> JavaType {
    JavaType::Class(ClassType::named(name))
}

#[test]
fn a_generic_class_reads_with_its_members_and_constants() {
    let boxed = fixture!("demo/Box.class");
    assert_eq!(boxed.major_version, 69);
    assert_eq!(boxed.name, "demo/Box");
    assert_eq!(boxed.super_name.as_deref(), Some("java/lang/Object"));
    assert_eq!(boxed.interfaces, ["java/util/function/Supplier"]);
    assert!(boxed.access.has(Access::PUBLIC));
    assert!(boxed.attributes.deprecated);
    assert_eq!(boxed.attributes.source_file.as_deref(), Some("Box.java"));
    let deprecated: Vec<&str> = boxed
        .attributes
        .visible_annotations
        .iter()
        .map(|a| a.type_descriptor.as_str())
        .collect();
    assert_eq!(deprecated, ["Ljava/lang/Deprecated;"]);

    let signature =
        class_signature(boxed.attributes.signature.as_deref().expect("generic")).expect("parses");
    let t = &signature.type_parameters[0];
    assert_eq!(t.name, "T");
    assert_eq!(t.class_bound, None, "only interfaces bound T");
    assert_eq!(t.interface_bounds.len(), 2);
    let JavaType::Class(comparable) = &t.interface_bounds[0] else {
        panic!("a class type");
    };
    assert_eq!(comparable.internal_name(), "java/lang/Comparable");
    assert_eq!(
        comparable.segments[0].arguments,
        [TypeArgument::Super(JavaType::Variable("T".into()))]
    );
    assert_eq!(signature.interfaces[0].segments[0].arguments.len(), 1);

    let value = |name: &str| field(&boxed, name).attributes.constant_value.clone();
    assert_eq!(value("SIZE"), Some(ConstantValue::Integer(42)));
    assert_eq!(value("BIG"), Some(ConstantValue::Long(1 << 40)));
    assert_eq!(value("HALF"), Some(ConstantValue::Double(0.5)));
    assert_eq!(
        value("GREETING"),
        Some(ConstantValue::String("h\u{e9}llo \u{1F600} \0 end".into())),
        "modified UTF-8: a zero and a character beyond the basic plane"
    );
    assert_eq!(value("value"), None);

    let table = field_signature(
        field(&boxed, "table")
            .attributes
            .signature
            .as_deref()
            .expect("generic"),
    )
    .expect("parses");
    let JavaType::Class(map) = table else {
        panic!("a class type");
    };
    let JavaType::Class(list) = (match &map.segments[0].arguments[1] {
        TypeArgument::Exact(list) => list.clone(),
        other => panic!("{other:?}"),
    }) else {
        panic!("a class type");
    };
    assert_eq!(
        list.segments[0].arguments,
        [TypeArgument::Extends(class("java/lang/Number"))]
    );
}

#[test]
fn methods_read_with_signatures_exceptions_and_parameters() {
    let boxed = fixture!("demo/Box.class");
    let of = method(&boxed, "of");
    assert!(of.access.has(Access::STATIC) && of.access.has(Access::VARARGS));
    assert_eq!(
        of.attributes.exceptions,
        ["java/io/IOException", "java/lang/IllegalStateException"]
    );
    let names: Vec<Option<&str>> = of
        .attributes
        .parameters
        .iter()
        .map(|p| p.name.as_deref())
        .collect();
    assert_eq!(names, [Some("name"), Some("items")]);
    let descriptor = method_descriptor(&of.descriptor).expect("parses");
    assert_eq!(
        descriptor.parameters,
        [
            class("java/lang/String"),
            JavaType::Array(Box::new(class("java/lang/Object")))
        ],
        "E extends T, which erases to Object"
    );
    assert_eq!(descriptor.return_type, class("java/util/List"));
    let signature =
        method_signature(of.attributes.signature.as_deref().expect("generic")).expect("parses");
    let names: Vec<&str> = signature
        .type_parameters
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(names, ["E", "T"]);
    assert_eq!(
        signature.type_parameters[0].class_bound,
        Some(JavaType::Variable("T".into()))
    );
    assert_eq!(
        signature.parameters[1],
        JavaType::Array(Box::new(JavaType::Variable("E".into())))
    );
    let get = boxed
        .methods
        .iter()
        .filter(|m| m.name == "get")
        .collect::<Vec<_>>();
    assert_eq!(get.len(), 2, "get and its bridge");
    assert!(
        get.iter()
            .any(|m| m.access.has(Access::BRIDGE | Access::SYNTHETIC))
    );
    let constructor = method(&boxed, "<init>");
    assert_eq!(
        method_descriptor(&constructor.descriptor)
            .expect("parses")
            .return_type,
        JavaType::Base(BaseType::Void)
    );
}

#[test]
fn nested_local_and_anonymous_classes_say_where_they_stand() {
    let boxed = fixture!("demo/Box.class");
    let inner: Vec<(&str, Option<&str>)> = boxed
        .attributes
        .inner_classes
        .iter()
        .map(|c| (c.inner.as_str(), c.name.as_deref()))
        .collect();
    assert!(inner.contains(&("demo/Box$Inner", Some("Inner"))));
    assert!(inner.contains(&("demo/Box$Nested", Some("Nested"))));
    assert!(inner.contains(&("demo/Box$1", None)), "anonymous");
    assert!(
        boxed
            .attributes
            .nest_members
            .contains(&"demo/Box$1".to_string())
    );

    let anonymous = fixture!("demo/Box$1.class");
    let enclosing = anonymous.attributes.enclosing_method.expect("enclosed");
    assert_eq!(enclosing.class, "demo/Box");
    assert_eq!(enclosing.method.map(|m| m.0).as_deref(), Some("of"));
    assert_eq!(anonymous.attributes.nest_host.as_deref(), Some("demo/Box"));

    let generic_inner = fixture!("demo/Box$Inner.class");
    let pair = field_signature(
        field(&generic_inner, "pair")
            .attributes
            .signature
            .as_deref()
            .expect("generic"),
    )
    .expect("parses");
    let JavaType::Class(entry) = pair else {
        panic!("a class type");
    };
    assert_eq!(entry.internal_name(), "java/util/Map$Entry");
    assert_eq!(
        entry.segments.len(),
        1,
        "Map is not generic here: one segment"
    );
}

#[test]
fn annotation_types_read_their_defaults() {
    let tagged = fixture!("demo/Tagged.class");
    assert!(tagged.access.has(Access::ANNOTATION | Access::INTERFACE));
    let default = |name: &str| {
        method(&tagged, name)
            .attributes
            .annotation_default
            .clone()
            .expect("a default")
    };
    assert_eq!(
        default("value"),
        ElementValue::Constant(b's', ConstantValue::String("none".into()))
    );
    assert_eq!(
        default("numbers"),
        ElementValue::Array(vec![
            ElementValue::Constant(b'I', ConstantValue::Integer(1)),
            ElementValue::Constant(b'I', ConstantValue::Integer(2)),
        ])
    );
    assert_eq!(
        default("type"),
        ElementValue::Class("Ljava/lang/Object;".into())
    );
    assert_eq!(
        default("kind"),
        ElementValue::Enum {
            type_descriptor: "Ljava/lang/annotation/ElementType;".into(),
            name: "FIELD".into(),
        }
    );
    let ElementValue::Annotation(nested) = default("nested") else {
        panic!("an annotation");
    };
    assert_eq!(nested.type_descriptor, "Ljava/lang/annotation/Retention;");
    assert_eq!(
        default("letter"),
        ElementValue::Constant(b'C', ConstantValue::Integer(i32::from(b'x')))
    );
    assert_eq!(
        default("flag"),
        ElementValue::Constant(b'Z', ConstantValue::Integer(1))
    );
    let target = &tagged.attributes.visible_annotations;
    assert_eq!(target.len(), 2);
}

#[test]
fn sealed_types_records_and_enums_read() {
    let shape = fixture!("shapes/Shape.class");
    assert!(shape.access.has(Access::INTERFACE | Access::ABSTRACT));
    assert_eq!(
        shape.attributes.permitted_subclasses,
        ["shapes/Shape$Circle", "shapes/Shape$Square"]
    );
    assert!(
        !method(&shape, "label").access.has(Access::ABSTRACT),
        "a default method"
    );

    let circle = fixture!("shapes/Shape$Circle.class");
    assert_eq!(circle.super_name.as_deref(), Some("java/lang/Record"));
    let components = circle.attributes.record.as_ref().expect("a record");
    assert_eq!(components.len(), 1);
    assert_eq!(components[0].name, "radius");
    assert_eq!(components[0].descriptor, "D");
    assert_eq!(
        field_descriptor(&components[0].descriptor).expect("parses"),
        JavaType::Base(BaseType::Double)
    );
    // @Deprecated cannot annotate a record component alone: it goes to the field.
    assert!(components[0].attributes.visible_annotations.is_empty());
    assert!(
        field(&circle, "radius")
            .attributes
            .visible_annotations
            .iter()
            .any(|a| a.type_descriptor == "Ljava/lang/Deprecated;")
    );

    let kind = fixture!("shapes/Shape$Kind.class");
    assert!(kind.access.has(Access::ENUM));
    let constants: Vec<&str> = kind
        .fields
        .iter()
        .filter(|f| f.access.has(Access::ENUM))
        .map(|f| f.name.as_str())
        .collect();
    assert_eq!(constants, ["ROUND", "ANGULAR"]);
}

#[test]
fn a_module_reads_its_directives() {
    let info = fixture!("module-info.class");
    assert!(info.access.has(Access::MODULE));
    let module = info.attributes.module.expect("a module");
    assert_eq!(module.name, "demo.shapes");
    let requires: Vec<(&str, bool, bool)> = module
        .requires
        .iter()
        .map(|r| {
            (
                r.module.as_str(),
                r.access.has(0x0020), // ACC_TRANSITIVE
                r.access.has(0x0040), // ACC_STATIC_PHASE
            )
        })
        .collect();
    assert!(requires.contains(&("java.logging", true, false)));
    assert!(requires.contains(&("java.compiler", false, true)));
    assert!(requires.iter().any(|r| r.0 == "java.base"));
    let exports: Vec<(&str, Vec<String>)> = module
        .exports
        .iter()
        .map(|e| (e.package.as_str(), e.to.clone()))
        .collect();
    assert_eq!(
        exports,
        [
            ("demo", Vec::new()),
            ("shapes", vec!["java.base".to_string()])
        ]
    );
    assert_eq!(module.opens[0].package, "shapes");
    assert_eq!(module.uses, ["java/util/function/Supplier"]);
    assert_eq!(
        module.provides,
        [(
            "java/lang/Runnable".to_string(),
            vec!["demo/Task".to_string()]
        )]
    );
    // javac leaves ModulePackages to the tools that package a module.
    assert!(info.attributes.module_packages.is_empty());
}

#[test]
fn signatures_and_descriptors_read_every_form() {
    let nested = field_signature("Ljava/util/Map<TK;TV;>.Entry<TK;TV;>;").expect("parses");
    let JavaType::Class(entry) = nested else {
        panic!("a class type");
    };
    assert_eq!(entry.internal_name(), "java/util/Map$Entry");
    assert_eq!(entry.segments[1].arguments.len(), 2);
    assert_eq!(
        field_signature("Ljava/util/List<*>;").expect("parses"),
        JavaType::Class(ClassType {
            segments: vec![ClassSegment {
                name: "java/util/List".into(),
                arguments: vec![TypeArgument::Any],
            }]
        })
    );
    assert_eq!(
        field_descriptor("[[I").expect("parses"),
        JavaType::Array(Box::new(JavaType::Array(Box::new(JavaType::Base(
            BaseType::Int
        )))))
    );
    let throwing =
        method_signature("<X:Ljava/lang/Throwable;>()V^TX;^Ljava/io/IOException;").expect("parses");
    assert_eq!(throwing.throws.len(), 2);
    assert_eq!(
        method_descriptor("(IJ[Ljava/lang/String;)Z")
            .expect("parses")
            .parameters
            .len(),
        3
    );
    let bad = [
        "",
        "V",
        "L;",
        "Ljava/lang/String",
        "TT;",
        "[",
        "Lx<>;",
        "Ix",
    ];
    for text in bad {
        assert!(field_descriptor(text).is_err(), "{text:?}");
    }
    assert!(field_signature("TT").is_err());
    assert!(method_descriptor("(V)V").is_err());
    assert!(method_descriptor("()").is_err());
    assert!(class_signature("<>Ljava/lang/Object;").is_err());
}

#[test]
fn broken_files_give_errors_not_panics() {
    let bytes: &[u8] = include_bytes!("../fixtures/classes/demo/Box.class");
    for len in 0..bytes.len() {
        let error = ClassFile::parse(&bytes[..len]).expect_err("cut short");
        assert_eq!(error.code(), "classfile.malformed");
    }
    let mut longer = bytes.to_vec();
    longer.push(0);
    assert!(ClassFile::parse(&longer).is_err(), "trailing bytes");
    // Every byte changed in turn: some still read, none panics.
    let mut seed: u32 = 0x9e37_79b9;
    for at in 0..bytes.len() {
        let mut changed = bytes.to_vec();
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        changed[at] ^= (seed >> 24) as u8 | 1;
        let _ = ClassFile::parse(&changed);
    }
    let error = ClassFile::parse(b"\xca\xfe\xba\xbf\0\0\0\x45").expect_err("magic");
    assert!(error.to_string().contains("magic"), "{error}");
}
