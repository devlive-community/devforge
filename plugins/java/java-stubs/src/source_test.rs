use crate::*;

fn stub(text: &str) -> FileStub {
    parse_stub(text, "Main")
}

fn class(name: &str) -> TypeRef {
    TypeRef::Class(ClassRef::named(name))
}

fn find<'a>(stub: &'a FileStub, name: &str) -> &'a TypeStub {
    stub.all_types()
        .into_iter()
        .find(|(n, _)| n == name)
        .map(|(_, t)| t)
        .unwrap_or_else(|| panic!("no type {name}"))
}

fn method<'a>(ty: &'a TypeStub, name: &str) -> &'a MethodStub {
    ty.methods
        .iter()
        .find(|m| m.name == name)
        .unwrap_or_else(|| panic!("no method {name}"))
}

fn field<'a>(ty: &'a TypeStub, name: &str) -> &'a FieldStub {
    ty.fields
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("no field {name}"))
}

const OUTER: &str = include_str!("../fixtures/src/demo/Outer.java");

#[test]
fn a_source_file_gives_its_package_imports_and_types() {
    let stub = stub(OUTER);
    assert!(!stub.binary);
    assert_eq!(stub.package.as_deref(), Some("demo"));
    let imports: Vec<&str> = stub.imports.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(
        imports,
        [
            "java.io.IOException",
            "java.io.Serializable",
            "java.util.List",
            "java.util.Map"
        ]
    );
    let names: Vec<String> = stub.all_types().into_iter().map(|(n, _)| n).collect();
    assert_eq!(
        names,
        [
            "demo.Outer",
            "demo.Outer.Inner",
            "demo.Outer.Nested",
            "demo.Outer.Kind",
            "demo.Outer.Point",
            "demo.Outer.Shape",
            "demo.Outer.Sealed",
            "demo.Outer.Leaf",
            "demo.Outer.Tag",
        ],
        "local and anonymous classes are left out"
    );
    let outer = find(&stub, "demo.Outer");
    assert!(
        outer
            .modifiers
            .has(Modifiers::PUBLIC | Modifiers::DEPRECATED)
    );
    assert_eq!(
        &OUTER[outer.offset.expect("offset") as usize..][..5],
        "Outer"
    );
    assert_eq!(outer.type_parameters[0].name, "T");
    assert_eq!(
        outer.type_parameters[0].bounds,
        [
            TypeRef::Class(ClassRef {
                name: "Comparable".into(),
                arguments: vec![TypeArgument::Type(class("T"))],
                outer: None,
            }),
            class("Serializable")
        ],
        "a source stub does not tell type variables"
    );
    assert_eq!(outer.annotations[0].name, "Deprecated");
}

#[test]
fn fields_keep_their_types_and_constant_initializers() {
    let stub = stub(OUTER);
    let outer = find(&stub, "demo.Outer");
    let initializer = |name: &str| field(outer, name).initializer.clone();
    assert_eq!(initializer("SIZE").as_deref(), Some("42"));
    assert_eq!(initializer("BIG").as_deref(), Some("1099511627776L"));
    assert_eq!(initializer("NAME").as_deref(), Some("\"a\\\"b\\n\""));
    assert_eq!(initializer("LETTER").as_deref(), Some("'x'"));
    assert_eq!(initializer("table"), None);
    let counts = field(outer, "counts");
    assert!(
        counts
            .modifiers
            .has(Modifiers::TRANSIENT | Modifiers::VOLATILE | Modifiers::PRIVATE)
    );
    assert_eq!(
        counts.ty,
        TypeRef::Array(Box::new(TypeRef::Primitive(Primitive::Int)))
    );
    let table = &field(outer, "table").ty;
    let TypeRef::Class(map) = table else {
        panic!("{table:?}");
    };
    assert_eq!(map.name, "Map");
    assert_eq!(
        map.arguments[1],
        TypeArgument::Type(TypeRef::Class(ClassRef {
            name: "List".into(),
            arguments: vec![TypeArgument::Extends(class("Number"))],
            outer: None,
        }))
    );
    let pair = &field(find(&stub, "demo.Outer.Inner"), "pair").ty;
    let TypeRef::Class(entry) = pair else {
        panic!("{pair:?}");
    };
    assert_eq!(
        entry.name, "Map.Entry",
        "parts without arguments join the name"
    );
    assert_eq!(entry.outer, None);
}

#[test]
fn methods_keep_their_signatures() {
    let stub = stub(OUTER);
    let outer = find(&stub, "demo.Outer");
    let of = method(outer, "of");
    assert!(of.modifiers.has(Modifiers::STATIC | Modifiers::VARARGS));
    assert_eq!(of.type_parameters[0].name, "E");
    let names: Vec<Option<&str>> = of.parameters.iter().map(|p| p.name.as_deref()).collect();
    assert_eq!(names, [Some("name"), Some("items")]);
    assert!(of.parameters[0].modifiers.has(Modifiers::FINAL));
    assert_eq!(of.parameters[1].ty, TypeRef::Array(Box::new(class("E"))));
    assert_eq!(of.throws, [class("IOException")]);
    assert_eq!(of.annotations[0].name, "SafeVarargs");
    let constructor = method(outer, "Outer");
    assert!(constructor.modifiers.has(Modifiers::CONSTRUCTOR));
    assert_eq!(constructor.return_type, TypeRef::Primitive(Primitive::Void));
    assert!(
        !outer.methods.iter().any(|m| m.name == "run"),
        "no members of anonymous classes"
    );

    let shape = find(&stub, "demo.Outer.Shape");
    assert!(method(shape, "label").modifiers.has(Modifiers::DEFAULT));
    assert!(method(shape, "unit").modifiers.has(Modifiers::STATIC));

    let point = find(&stub, "demo.Outer.Point");
    let components: Vec<&str> = point.components.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(components, ["x", "ys"]);
    assert!(point.modifiers.has(Modifiers::VARARGS));
    let compact = method(point, "Point");
    let names: Vec<Option<&str>> = compact
        .parameters
        .iter()
        .map(|p| p.name.as_deref())
        .collect();
    assert_eq!(
        names,
        [Some("x"), Some("ys")],
        "a compact constructor takes the components"
    );

    let kind = find(&stub, "demo.Outer.Kind");
    let constants: Vec<&str> = kind
        .fields
        .iter()
        .filter(|f| f.modifiers.has(Modifiers::ENUM_CONSTANT))
        .map(|f| f.name.as_str())
        .collect();
    assert_eq!(constants, ["ROUND", "ANGULAR"]);

    let sealed = find(&stub, "demo.Outer.Sealed");
    assert!(sealed.modifiers.has(Modifiers::SEALED));
    assert_eq!(sealed.permits, [class("Leaf")]);
}

#[test]
fn annotation_values_are_literals_or_source_text() {
    let stub = stub(OUTER);
    let tag = find(&stub, "demo.Outer.Tag");
    let default = |name: &str| method(tag, name).default_value.clone().expect("a default");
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
    assert_eq!(default("type"), AnnotationValue::Class(class("Object")));
    assert_eq!(
        default("kind"),
        AnnotationValue::Expression("Kind.ROUND".into())
    );

    let annotated = stub_of_annotations();
    let arguments = &annotated.types[0].annotations[0].arguments;
    assert_eq!(arguments[0].0, "value", "a lone value is named value");
    assert_eq!(arguments[0].1, AnnotationValue::Literal("\"x\"".into()));
    assert_eq!(
        arguments[1],
        (
            "nested".to_string(),
            AnnotationValue::Annotation(Annotation {
                name: "B".into(),
                arguments: vec![("n".into(), AnnotationValue::Expression("1+2".into()))],
            })
        )
    );
}

fn stub_of_annotations() -> FileStub {
    stub("@a.A(value = \"x\", nested = @B(n = 1 + 2)) class C {}")
}

#[test]
fn modules_imports_and_implicit_classes_read() {
    let module = stub(
        "/** M */ @Deprecated open module a.b { requires transitive static c.d; requires e; \
         exports p.q; exports r to s.t, u; opens v to w; uses x.Y; provides x.Y with z.Z, z.W; }",
    );
    let m = module.module.expect("a module");
    assert_eq!(m.name, "a.b");
    assert!(m.open);
    assert_eq!(m.annotations.len(), 1);
    assert_eq!(
        m.requires,
        [
            RequiresStub {
                module: "c.d".into(),
                transitive: true,
                is_static: true
            },
            RequiresStub {
                module: "e".into(),
                transitive: false,
                is_static: false
            }
        ]
    );
    assert_eq!(m.exports[1].to, ["s.t", "u"]);
    assert_eq!(m.opens[0].package, "v");
    assert_eq!(m.uses, ["x.Y"]);
    assert_eq!(
        m.provides,
        [(
            "x.Y".to_string(),
            vec!["z.Z".to_string(), "z.W".to_string()]
        )]
    );

    let imports = stub("import static a.B.*; import module java.base; import c.D;");
    let flags: Vec<(&str, bool, bool, bool)> = imports
        .imports
        .iter()
        .map(|i| (i.name.as_str(), i.is_static, i.is_module, i.on_demand))
        .collect();
    assert_eq!(
        flags,
        [
            ("a.B", true, false, true),
            ("java.base", false, true, false),
            ("c.D", false, false, false)
        ]
    );

    let implicit = stub("void main() {} final int x = 1; class Helper {}");
    assert_eq!(implicit.types.len(), 1);
    let main = &implicit.types[0];
    assert_eq!(main.name, "Main");
    assert_eq!(main.methods[0].name, "main");
    assert_eq!(main.fields[0].initializer.as_deref(), Some("1"));
    assert_eq!(main.types[0].name, "Helper");
}

#[test]
fn a_broken_file_still_gives_what_it_declares() {
    let stub = stub("package a; class A extends { int x = ; void m( { } class B { String s; ");
    let names: Vec<String> = stub.all_types().into_iter().map(|(n, _)| n).collect();
    assert!(names.contains(&"a.A".to_string()), "{names:?}");
    let a = find(&stub, "a.A");
    assert!(a.fields.iter().any(|f| f.name == "x"));
    let empty = parse_stub("", "Empty");
    assert_eq!(empty, FileStub::default());
}
