//! Facts: one answer about one place of a file, as javac and DevForge both write them.

use devforge_java_stubs::{TypeArgument, TypeRef};

/// The types of a declaration: `a.B#extends.0`, `a.B#field`, `a.B#m@0.param.1`...
pub const DECL: &str = "decl";
/// The declared type of a local variable, keyed by where its name is.
pub const LTYPE: &str = "ltype";
/// What a simple name in an expression stands for, keyed by where it is.
pub const NAME: &str = "name";

/// The value of a name that is no local variable: a field.
pub const OUTSIDE: &str = "outside";
/// javac's value when its answer cannot be compared: an erroneous type, a local class, a union.
pub const SKIP: &str = "?";

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fact {
    /// The file's path, as the files were given.
    pub file: String,
    pub kind: String,
    pub key: String,
    pub value: String,
}

impl Fact {
    pub fn new(file: &str, kind: &str, key: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            file: file.to_string(),
            kind: kind.to_string(),
            key: key.into(),
            value: value.into(),
        }
    }
}

/// The facts of the tab-separated lines of `text`: file, kind, key, value. Blank lines and
/// lines with fewer fields are left out.
pub fn parse(text: &str) -> Vec<Fact> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.splitn(4, '\t');
            let file = fields.next()?;
            let kind = fields.next()?;
            let key = fields.next()?;
            let value = fields.next()?;
            Some(Fact::new(file, kind, key, value))
        })
        .collect()
}

/// A resolved type as facts write it: binary names with the type's own arguments
/// (`java.util.Map$Entry<K,V>`), `int[]`, `? extends T`; `!` where it is not known.
pub fn render(ty: &TypeRef) -> String {
    let mut out = String::new();
    write_type(&mut out, ty);
    out
}

fn write_type(out: &mut String, ty: &TypeRef) {
    match ty {
        TypeRef::Primitive(primitive) => out.push_str(primitive.keyword()),
        TypeRef::Class(class) => {
            out.push_str(&class.name);
            if !class.arguments.is_empty() {
                out.push('<');
                for (index, argument) in class.arguments.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    match argument {
                        TypeArgument::Type(ty) => write_type(out, ty),
                        TypeArgument::Any => out.push('?'),
                        TypeArgument::Extends(ty) => {
                            out.push_str("? extends ");
                            write_type(out, ty);
                        }
                        TypeArgument::Super(ty) => {
                            out.push_str("? super ");
                            write_type(out, ty);
                        }
                    }
                }
                out.push('>');
            }
        }
        TypeRef::Array(element) => {
            write_type(out, element);
            out.push_str("[]");
        }
        TypeRef::Variable(name) => out.push_str(name),
        TypeRef::Unknown => out.push('!'),
    }
}

#[cfg(test)]
#[path = "fact_test.rs"]
mod tests;
