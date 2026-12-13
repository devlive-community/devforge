use super::*;

fn class(name: &str) -> TypeRef {
    TypeRef::Class(ClassRef::named(name))
}

fn annotation(name: &str) -> Annotation {
    Annotation {
        name: name.into(),
        arguments: Vec::new(),
    }
}

/// A stub using every part of the model.
fn sample() -> FileStub {
    let list_of_t = TypeRef::Class(ClassRef {
        name: "List".into(),
        arguments: vec![TypeArgument::Extends(TypeRef::Variable("T".into()))],
        outer: None,
    });
    let inner = TypeRef::Class(ClassRef {
        name: "Inner".into(),
        arguments: vec![TypeArgument::Any, TypeArgument::Super(class("Number"))],
        outer: Some(Box::new(ClassRef {
            name: "Outer".into(),
            arguments: vec![TypeArgument::Type(TypeRef::Primitive(Primitive::Int))],
            outer: None,
        })),
    });
    let mut boxed = TypeStub::new(TypeKind::Class, "Box");
    boxed.modifiers = Modifiers(Modifiers::PUBLIC).with(Modifiers::SEALED);
    boxed.annotations = vec![Annotation {
        name: "Tagged".into(),
        arguments: vec![
            ("value".into(), AnnotationValue::Literal("\"none\"".into())),
            (
                "numbers".into(),
                AnnotationValue::Array(vec![
                    AnnotationValue::Literal("1".into()),
                    AnnotationValue::Expression("SIZE + 1".into()),
                ]),
            ),
            (
                "kind".into(),
                AnnotationValue::Enum(ClassRef::named("ElementType"), "TYPE".into()),
            ),
            ("type".into(), AnnotationValue::Class(class("String"))),
            (
                "nested".into(),
                AnnotationValue::Annotation(annotation("Retention")),
            ),
        ],
    }];
    boxed.type_parameters = vec![TypeParameter {
        name: "T".into(),
        bounds: vec![class("Comparable"), class("Serializable")],
        annotations: vec![annotation("NonNull")],
    }];
    boxed.extends = vec![class("Base")];
    boxed.implements = vec![list_of_t.clone()];
    boxed.permits = vec![class("Box.Small")];
    boxed.fields = vec![
        FieldStub {
            name: "SIZE".into(),
            modifiers: Modifiers(Modifiers::PUBLIC | Modifiers::STATIC | Modifiers::FINAL),
            annotations: Vec::new(),
            ty: TypeRef::Primitive(Primitive::Int),
            initializer: Some("42".into()),
            offset: Some(120),
        },
        FieldStub {
            name: "grid".into(),
            modifiers: Modifiers::default(),
            annotations: vec![annotation("Deprecated")],
            ty: TypeRef::Array(Box::new(TypeRef::Array(Box::new(inner)))),
            initializer: None,
            offset: None,
        },
    ];
    boxed.methods = vec![
        MethodStub {
            name: "Box".into(),
            modifiers: Modifiers(Modifiers::CONSTRUCTOR | Modifiers::PUBLIC),
            annotations: Vec::new(),
            type_parameters: Vec::new(),
            parameters: vec![ParameterStub {
                name: Some("value".into()),
                ty: TypeRef::Variable("T".into()),
                modifiers: Modifiers(Modifiers::FINAL),
                annotations: Vec::new(),
            }],
            return_type: TypeRef::Primitive(Primitive::Void),
            throws: Vec::new(),
            default_value: None,
            offset: Some(200),
        },
        MethodStub {
            name: "of".into(),
            modifiers: Modifiers(Modifiers::STATIC | Modifiers::VARARGS),
            annotations: Vec::new(),
            type_parameters: vec![TypeParameter {
                name: "E".into(),
                bounds: Vec::new(),
                annotations: Vec::new(),
            }],
            parameters: vec![ParameterStub {
                name: None,
                ty: TypeRef::Array(Box::new(TypeRef::Variable("E".into()))),
                modifiers: Modifiers::default(),
                annotations: vec![annotation("Nullable")],
            }],
            return_type: list_of_t,
            throws: vec![class("IOException"), TypeRef::Unknown],
            default_value: Some(AnnotationValue::Literal("'x'".into())),
            offset: None,
        },
    ];
    let mut small = TypeStub::new(TypeKind::Record, "Small");
    small.components = vec![ComponentStub {
        name: "size".into(),
        ty: TypeRef::Primitive(Primitive::Double),
        annotations: vec![annotation("Positive")],
        offset: Some(300),
    }];
    let mut kind = TypeStub::new(TypeKind::Enum, "Kind");
    kind.fields.push(FieldStub {
        name: "ROUND".into(),
        modifiers: Modifiers(Modifiers::ENUM_CONSTANT),
        annotations: Vec::new(),
        ty: class("Kind"),
        initializer: None,
        offset: None,
    });
    small.types.push(kind);
    boxed.types.push(small);
    FileStub {
        binary: false,
        package: Some("demo.shapes".into()),
        package_annotations: vec![annotation("NonNullByDefault")],
        imports: vec![
            ImportStub {
                name: "java.util.List".into(),
                is_static: false,
                is_module: false,
                on_demand: false,
                offset: Some(20),
            },
            ImportStub {
                name: "java.lang.Math".into(),
                is_static: true,
                is_module: true,
                on_demand: true,
                offset: None,
            },
        ],
        module: Some(ModuleStub {
            name: "demo.shapes".into(),
            open: true,
            annotations: vec![annotation("Deprecated")],
            requires: vec![RequiresStub {
                module: "java.logging".into(),
                transitive: true,
                is_static: false,
            }],
            exports: vec![ExportsStub {
                package: "demo".into(),
                to: vec!["java.base".into()],
            }],
            opens: vec![ExportsStub {
                package: "shapes".into(),
                to: Vec::new(),
            }],
            uses: vec!["java.util.function.Supplier".into()],
            provides: vec![("java.lang.Runnable".into(), vec!["demo.Task".into()])],
            offset: Some(0),
        }),
        types: vec![boxed, TypeStub::new(TypeKind::Annotation, "Tagged")],
    }
}

#[test]
fn a_stub_reads_back_as_written() {
    let stub = sample();
    let bytes = stub.to_bytes();
    assert_eq!(FileStub::from_bytes(&bytes).expect("reads"), stub);
    let empty = FileStub::default();
    assert_eq!(
        FileStub::from_bytes(&empty.to_bytes()).expect("reads"),
        empty
    );
    for kind in TypeKind::ALL {
        let stub = FileStub {
            binary: true,
            types: vec![TypeStub::new(kind, "T")],
            ..FileStub::default()
        };
        assert_eq!(FileStub::from_bytes(&stub.to_bytes()).expect("reads"), stub);
    }
    let primitives: Vec<FieldStub> = Primitive::ALL
        .iter()
        .map(|p| FieldStub {
            name: p.keyword().into(),
            modifiers: Modifiers(u32::MAX),
            annotations: Vec::new(),
            ty: TypeRef::Primitive(*p),
            initializer: None,
            offset: Some(u32::MAX),
        })
        .collect();
    let mut holder = TypeStub::new(TypeKind::Class, "P");
    holder.fields = primitives;
    let stub = FileStub {
        types: vec![holder],
        ..FileStub::default()
    };
    assert_eq!(FileStub::from_bytes(&stub.to_bytes()).expect("reads"), stub);
}

#[test]
fn each_string_is_stored_once() {
    let mut ty = TypeStub::new(TypeKind::Class, "Many");
    for i in 0..200 {
        ty.methods.push(MethodStub {
            name: format!("m{}", i % 4),
            modifiers: Modifiers::default(),
            annotations: Vec::new(),
            type_parameters: Vec::new(),
            parameters: vec![ParameterStub {
                name: Some("value".into()),
                ty: class("java.lang.String"),
                modifiers: Modifiers::default(),
                annotations: Vec::new(),
            }],
            return_type: class("java.util.Map$Entry"),
            throws: Vec::new(),
            default_value: None,
            offset: None,
        });
    }
    let bytes = FileStub {
        types: vec![ty],
        ..FileStub::default()
    }
    .to_bytes();
    assert_eq!(
        bytes
            .windows(16)
            .filter(|w| w == b"java.lang.String")
            .count(),
        1
    );
    // Each method's two type names alone are 35 bytes as text; the whole method is about 20.
    assert!(bytes.len() < 200 * 24, "{} bytes", bytes.len());
}

#[test]
fn the_types_of_a_file_are_named_canonically() {
    let stub = sample();
    let names: Vec<String> = stub.all_types().into_iter().map(|(name, _)| name).collect();
    assert_eq!(
        names,
        [
            "demo.shapes.Box",
            "demo.shapes.Box.Small",
            "demo.shapes.Box.Small.Kind",
            "demo.shapes.Tagged"
        ]
    );
    let unnamed = FileStub {
        types: vec![TypeStub::new(TypeKind::Class, "Main")],
        ..FileStub::default()
    };
    assert_eq!(unnamed.all_types()[0].0, "Main");
}

#[test]
fn broken_bytes_give_errors_not_panics() {
    let bytes = sample().to_bytes();
    for len in 0..bytes.len() {
        let error = FileStub::from_bytes(&bytes[..len]).expect_err("cut short");
        assert_eq!(error.code(), "java.stubs.corrupt");
    }
    let mut longer = bytes.clone();
    longer.push(0);
    assert!(FileStub::from_bytes(&longer).is_err(), "trailing bytes");
    let mut seed: u32 = 11;
    for at in 0..bytes.len() {
        for _ in 0..4 {
            let mut changed = bytes.clone();
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            changed[at] ^= (seed >> 24) as u8 | 1;
            let _ = FileStub::from_bytes(&changed);
        }
    }
    let mut other_version = bytes.clone();
    other_version[4] = FORMAT_VERSION + 1;
    let error = FileStub::from_bytes(&other_version).expect_err("version");
    assert!(error.to_string().contains("version"), "{error}");
    assert!(FileStub::from_bytes(b"JSTA\x01").is_err());
}

#[test]
fn nesting_too_deep_does_not_read() {
    let mut ty = TypeRef::Primitive(Primitive::Int);
    for _ in 0..500 {
        ty = TypeRef::Array(Box::new(ty));
    }
    let mut holder = TypeStub::new(TypeKind::Class, "Deep");
    holder.fields.push(FieldStub {
        name: "f".into(),
        modifiers: Modifiers::default(),
        annotations: Vec::new(),
        ty,
        initializer: None,
        offset: None,
    });
    let bytes = FileStub {
        types: vec![holder],
        ..FileStub::default()
    }
    .to_bytes();
    let error = FileStub::from_bytes(&bytes).expect_err("too deep");
    assert!(error.to_string().contains("depth"), "{error}");
}
