//! The types.

use std::fmt;

use devforge_java_stubs::{ClassRef, Primitive, TypeArgument, TypeRef};

/// A type.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Ty {
    /// `void` among them, for a method's result.
    Primitive(Primitive),
    /// A class or interface type: the class's binary name and its type arguments (none for a
    /// raw or non-generic type), with the type it is a member of when that one is
    /// parameterized.
    Class {
        name: String,
        args: Vec<TyArg>,
        outer: Option<Box<Ty>>,
    },
    Array(Box<Ty>),
    /// A type variable, by name.
    Variable(String),
    /// The type of `null`.
    Null,
    /// `A & B`: a type variable's bounds, a cast's types.
    Intersection(Vec<Ty>),
    /// A wildcard captured (JLS 5.1.10): a fresh type variable between its bounds.
    Captured(Box<Captured>),
    /// What is not known: an unresolved name, a broken expression. It converts to and from
    /// anything, so one error does not make others.
    Error,
}

/// A captured wildcard: its own type variable, told apart by `id`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Captured {
    pub id: u32,
    pub upper: Ty,
    /// For `? super T`: `T`.
    pub lower: Option<Ty>,
    /// The wildcard captured, for showing it.
    pub wildcard: TyArg,
}

/// A type argument.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TyArg {
    Type(Ty),
    /// `?`
    Any,
    /// `? extends T`
    Extends(Ty),
    /// `? super T`
    Super(Ty),
}

impl Ty {
    pub const OBJECT: &'static str = "java.lang.Object";
    pub const STRING: &'static str = "java.lang.String";

    /// The class type `name` without arguments.
    pub fn class(name: &str) -> Self {
        Self::Class {
            name: name.to_string(),
            args: Vec::new(),
            outer: None,
        }
    }

    pub fn object() -> Self {
        Self::class(Self::OBJECT)
    }

    pub fn array(element: Ty) -> Self {
        Self::Array(Box::new(element))
    }

    /// The type a resolved type reference writes: classes by binary name. A name left
    /// unresolved (not a binary name of a known class) is still a class type; an unknown
    /// reference is [`Ty::Error`].
    pub fn from_resolved(ty: &TypeRef) -> Self {
        match ty {
            TypeRef::Primitive(p) => Self::Primitive(*p),
            TypeRef::Class(class) => Self::from_class(class),
            TypeRef::Variable(name) => Self::Variable(name.clone()),
            TypeRef::Array(element) => Self::array(Self::from_resolved(element)),
            TypeRef::Unknown => Self::Error,
        }
    }

    fn from_class(class: &ClassRef) -> Self {
        Self::Class {
            name: class.name.clone(),
            args: class
                .arguments
                .iter()
                .map(|argument| match argument {
                    TypeArgument::Type(t) => TyArg::Type(Self::from_resolved(t)),
                    TypeArgument::Any => TyArg::Any,
                    TypeArgument::Extends(t) => TyArg::Extends(Self::from_resolved(t)),
                    TypeArgument::Super(t) => TyArg::Super(Self::from_resolved(t)),
                })
                .collect(),
            outer: class
                .outer
                .as_ref()
                .map(|outer| Box::new(Self::from_class(outer))),
        }
    }

    pub fn is_primitive(&self) -> bool {
        matches!(self, Self::Primitive(p) if *p != Primitive::Void)
    }

    pub fn is_void(&self) -> bool {
        matches!(self, Self::Primitive(Primitive::Void))
    }

    /// A reference type: a class, an array, a variable, `null` or an intersection.
    pub fn is_reference(&self) -> bool {
        matches!(
            self,
            Self::Class { .. }
                | Self::Array(_)
                | Self::Variable(_)
                | Self::Null
                | Self::Intersection(_)
                | Self::Captured(_)
        )
    }

    /// A numeric primitive type: not `boolean` nor `void`.
    pub fn is_numeric(&self) -> bool {
        matches!(self, Self::Primitive(p) if !matches!(p, Primitive::Boolean | Primitive::Void))
    }

    /// The class name of a class type.
    pub fn class_name(&self) -> Option<&str> {
        match self {
            Self::Class { name, .. } => Some(name),
            _ => None,
        }
    }

    /// The primitive type a box class holds (`java.lang.Integer` holds `int`).
    pub fn unboxed(&self) -> Option<Primitive> {
        let name = self.class_name()?;
        Primitive::ALL
            .into_iter()
            .find(|&p| p != Primitive::Void && box_of(p) == name)
    }

    /// The class boxing a primitive type.
    pub fn boxed(primitive: Primitive) -> Option<Self> {
        (primitive != Primitive::Void).then(|| Self::class(box_of(primitive)))
    }
}

/// The box class of a primitive type.
pub fn box_of(primitive: Primitive) -> &'static str {
    match primitive {
        Primitive::Boolean => "java.lang.Boolean",
        Primitive::Byte => "java.lang.Byte",
        Primitive::Short => "java.lang.Short",
        Primitive::Char => "java.lang.Character",
        Primitive::Int => "java.lang.Integer",
        Primitive::Long => "java.lang.Long",
        Primitive::Float => "java.lang.Float",
        Primitive::Double => "java.lang.Double",
        Primitive::Void => "java.lang.Void",
    }
}

impl fmt::Display for Ty {
    /// As Java source writes it, classes by their binary names.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Primitive(p) => f.write_str(p.keyword()),
            Self::Class { name, args, .. } => {
                f.write_str(name)?;
                if !args.is_empty() {
                    f.write_str("<")?;
                    for (i, arg) in args.iter().enumerate() {
                        if i > 0 {
                            f.write_str(", ")?;
                        }
                        match arg {
                            TyArg::Type(t) => write!(f, "{t}")?,
                            TyArg::Any => f.write_str("?")?,
                            TyArg::Extends(t) => write!(f, "? extends {t}")?,
                            TyArg::Super(t) => write!(f, "? super {t}")?,
                        }
                    }
                    f.write_str(">")?;
                }
                Ok(())
            }
            Self::Array(element) => write!(f, "{element}[]"),
            Self::Variable(name) => f.write_str(name),
            Self::Null => f.write_str("null"),
            Self::Intersection(types) => {
                for (i, t) in types.iter().enumerate() {
                    if i > 0 {
                        f.write_str(" & ")?;
                    }
                    write!(f, "{t}")?;
                }
                Ok(())
            }
            Self::Captured(captured) => {
                write!(f, "capture#{} of ", captured.id)?;
                match &captured.wildcard {
                    TyArg::Any => f.write_str("?"),
                    TyArg::Extends(t) => write!(f, "? extends {t}"),
                    TyArg::Super(t) => write!(f, "? super {t}"),
                    TyArg::Type(t) => write!(f, "{t}"),
                }
            }
            Self::Error => f.write_str("<error>"),
        }
    }
}

#[cfg(test)]
#[path = "ty_test.rs"]
mod tests;
