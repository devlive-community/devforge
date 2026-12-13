//! The stub model: what a Java file declares, without the bodies. A source file and a class
//! file give the same model; [`FileStub::binary`] tells which, and so how names read.

/// Modifiers and other flags of a declaration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Modifiers(pub u32);

impl Modifiers {
    pub const PUBLIC: u32 = 1;
    pub const PROTECTED: u32 = 1 << 1;
    pub const PRIVATE: u32 = 1 << 2;
    pub const STATIC: u32 = 1 << 3;
    pub const FINAL: u32 = 1 << 4;
    pub const ABSTRACT: u32 = 1 << 5;
    pub const SEALED: u32 = 1 << 6;
    pub const NON_SEALED: u32 = 1 << 7;
    pub const STRICTFP: u32 = 1 << 8;
    pub const DEFAULT: u32 = 1 << 9;
    pub const SYNCHRONIZED: u32 = 1 << 10;
    pub const NATIVE: u32 = 1 << 11;
    pub const TRANSIENT: u32 = 1 << 12;
    pub const VOLATILE: u32 = 1 << 13;
    /// A method's last parameter is `...`, or a record's last component.
    pub const VARARGS: u32 = 1 << 14;
    /// `@Deprecated`, the `Deprecated` attribute or a `@deprecated` Javadoc tag.
    pub const DEPRECATED: u32 = 1 << 15;
    /// Made by the compiler: a bridge method, an accessor, an enum's `values`...
    pub const SYNTHETIC: u32 = 1 << 16;
    /// A field that is an enum constant.
    pub const ENUM_CONSTANT: u32 = 1 << 17;
    /// A method that is a constructor.
    pub const CONSTRUCTOR: u32 = 1 << 18;

    pub fn has(self, flag: u32) -> bool {
        self.0 & flag != 0
    }

    pub fn with(self, flag: u32) -> Self {
        Self(self.0 | flag)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Primitive {
    Boolean,
    Byte,
    Short,
    Char,
    Int,
    Long,
    Float,
    Double,
    Void,
}

impl Primitive {
    pub const ALL: [Self; 9] = [
        Self::Boolean,
        Self::Byte,
        Self::Short,
        Self::Char,
        Self::Int,
        Self::Long,
        Self::Float,
        Self::Double,
        Self::Void,
    ];

    pub fn keyword(self) -> &'static str {
        match self {
            Self::Boolean => "boolean",
            Self::Byte => "byte",
            Self::Short => "short",
            Self::Char => "char",
            Self::Int => "int",
            Self::Long => "long",
            Self::Float => "float",
            Self::Double => "double",
            Self::Void => "void",
        }
    }
}

/// A type as a declaration writes it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TypeRef {
    Primitive(Primitive),
    Class(ClassRef),
    /// A type variable: a class file tells one apart; a source file writes it as a class
    /// name, for name resolution to tell.
    Variable(String),
    Array(Box<TypeRef>),
    /// What could not be read: a broken source, a signature that did not parse.
    Unknown,
}

/// A class or interface type.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClassRef {
    /// In a source stub the name as written (`List`, `Map.Entry`, `java.util.List`); in a
    /// binary stub the binary name (`java.util.Map$Entry`).
    pub name: String,
    pub arguments: Vec<TypeArgument>,
    /// The class around it when that one has type arguments: `Outer<A>.Inner<B>` is `Inner`
    /// in `Outer<A>`.
    pub outer: Option<Box<ClassRef>>,
}

impl ClassRef {
    pub fn named(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            arguments: Vec::new(),
            outer: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TypeArgument {
    Type(TypeRef),
    /// `?`
    Any,
    /// `? extends T`
    Extends(TypeRef),
    /// `? super T`
    Super(TypeRef),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TypeParameter {
    pub name: String,
    /// The bounds in order: `T extends A & B`.
    pub bounds: Vec<TypeRef>,
    pub annotations: Vec<Annotation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Annotation {
    /// As written in a source stub, the binary name in a binary stub.
    pub name: String,
    /// Each element with its value; a single `value` for `@A(x)`.
    pub arguments: Vec<(String, AnnotationValue)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AnnotationValue {
    /// A constant as a Java literal: `42`, `1L`, `0.5`, `'x'`, `true`, `"text"`.
    Literal(String),
    /// An enum constant: its type and name.
    Enum(ClassRef, String),
    /// A class literal: `String.class`.
    Class(TypeRef),
    Annotation(Annotation),
    Array(Vec<AnnotationValue>),
    /// Source text of a value that is none of these as written (`A.B + 1`, a constant's
    /// name), for name resolution to work out.
    Expression(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TypeKind {
    Class,
    Interface,
    Enum,
    Record,
    Annotation,
}

impl TypeKind {
    pub const ALL: [Self; 5] = [
        Self::Class,
        Self::Interface,
        Self::Enum,
        Self::Record,
        Self::Annotation,
    ];
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TypeStub {
    pub kind: TypeKind,
    /// The simple name.
    pub name: String,
    pub modifiers: Modifiers,
    pub annotations: Vec<Annotation>,
    pub type_parameters: Vec<TypeParameter>,
    /// The superclass of a class, the superinterfaces of an interface.
    pub extends: Vec<TypeRef>,
    pub implements: Vec<TypeRef>,
    pub permits: Vec<TypeRef>,
    pub components: Vec<ComponentStub>,
    pub fields: Vec<FieldStub>,
    pub methods: Vec<MethodStub>,
    /// Member types.
    pub types: Vec<TypeStub>,
    /// Where its name starts in a source file.
    pub offset: Option<u32>,
}

impl TypeStub {
    pub fn new(kind: TypeKind, name: impl Into<String>) -> Self {
        Self {
            kind,
            name: name.into(),
            modifiers: Modifiers::default(),
            annotations: Vec::new(),
            type_parameters: Vec::new(),
            extends: Vec::new(),
            implements: Vec::new(),
            permits: Vec::new(),
            components: Vec::new(),
            fields: Vec::new(),
            methods: Vec::new(),
            types: Vec::new(),
            offset: None,
        }
    }
}

/// A record component.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ComponentStub {
    pub name: String,
    pub ty: TypeRef,
    pub annotations: Vec<Annotation>,
    pub offset: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FieldStub {
    pub name: String,
    pub modifiers: Modifiers,
    pub annotations: Vec<Annotation>,
    pub ty: TypeRef,
    /// The initializer as Java source when it may be a constant: a literal, or an expression
    /// of a final field. A class file's constant is written as a literal.
    pub initializer: Option<String>,
    pub offset: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MethodStub {
    /// The method's name; a constructor's is its class's, flagged [`Modifiers::CONSTRUCTOR`].
    pub name: String,
    pub modifiers: Modifiers,
    pub annotations: Vec<Annotation>,
    pub type_parameters: Vec<TypeParameter>,
    pub parameters: Vec<ParameterStub>,
    /// `void` for a constructor.
    pub return_type: TypeRef,
    pub throws: Vec<TypeRef>,
    /// The default of an annotation type's element.
    pub default_value: Option<AnnotationValue>,
    pub offset: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ParameterStub {
    /// None when a class file does not keep it.
    pub name: Option<String>,
    pub ty: TypeRef,
    pub modifiers: Modifiers,
    pub annotations: Vec<Annotation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ImportStub {
    /// Dotted: `java.util.List`, `java.util` for `java.util.*`.
    pub name: String,
    pub is_static: bool,
    /// `import module java.base;`: the name is a module's.
    pub is_module: bool,
    /// `.*`
    pub on_demand: bool,
    pub offset: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ModuleStub {
    pub name: String,
    pub open: bool,
    pub annotations: Vec<Annotation>,
    pub requires: Vec<RequiresStub>,
    pub exports: Vec<ExportsStub>,
    pub opens: Vec<ExportsStub>,
    /// Service types, as names of the stub's kind.
    pub uses: Vec<String>,
    /// Each service with its implementations.
    pub provides: Vec<(String, Vec<String>)>,
    pub offset: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RequiresStub {
    pub module: String,
    pub transitive: bool,
    pub is_static: bool,
}

/// An `exports` or `opens`: a package, to the modules named or to all.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExportsStub {
    pub package: String,
    pub to: Vec<String>,
}

/// The stub of a file.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct FileStub {
    /// From a class file: names are binary and resolved, types variables told apart. From a
    /// source file: names are as written.
    pub binary: bool,
    /// Dotted; none for the unnamed package.
    pub package: Option<String>,
    pub package_annotations: Vec<Annotation>,
    pub imports: Vec<ImportStub>,
    pub module: Option<ModuleStub>,
    /// Top-level types.
    pub types: Vec<TypeStub>,
}

impl FileStub {
    /// Every type it declares, member types too, with its canonical name
    /// (`java.util.Map.Entry`), outer types first.
    pub fn all_types(&self) -> Vec<(String, &TypeStub)> {
        fn walk<'a>(prefix: &str, types: &'a [TypeStub], found: &mut Vec<(String, &'a TypeStub)>) {
            for ty in types {
                let name = if prefix.is_empty() {
                    ty.name.clone()
                } else {
                    format!("{prefix}.{}", ty.name)
                };
                found.push((name.clone(), ty));
                walk(&name, &ty.types, found);
            }
        }
        let mut found = Vec::new();
        walk(
            self.package.as_deref().unwrap_or(""),
            &self.types,
            &mut found,
        );
        found
    }
}
