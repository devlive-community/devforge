//! The binary form of stubs: a magic and version, a table of the strings, then the tree, its
//! numbers as variable-length integers and its strings as indexes into the table. Each string
//! is stored once however often it appears, so the type and package names that fill stubs
//! cost a byte or two each.

use std::collections::HashMap;

use devforge_base::{Error, Result};

use crate::model::*;

const MAGIC: &[u8; 4] = b"JSTB";
/// Raised whenever the binary form changes; stubs of another version do not read.
pub const FORMAT_VERSION: u8 = 1;
/// Nesting deeper than this does not read: no stub is that deep, and broken bytes must not
/// overflow the stack.
const MAX_DEPTH: u32 = 200;

fn corrupt(reason: &'static str) -> Error {
    Error::new("java.stubs.corrupt").with("reason", reason)
}

impl FileStub {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut writer = Writer::default();
        self.put(&mut writer);
        let mut bytes = Vec::with_capacity(writer.body.len() + writer.table.len() * 8 + 8);
        bytes.extend(MAGIC);
        bytes.push(FORMAT_VERSION);
        varint(&mut bytes, writer.table.len() as u64);
        for text in &writer.table {
            varint(&mut bytes, text.len() as u64);
            bytes.extend(text.as_bytes());
        }
        bytes.extend(writer.body);
        bytes
    }

    /// The stub of `bytes`; `java.stubs.corrupt` (`reason`) when they are not one of this
    /// version.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let rest = bytes.strip_prefix(MAGIC).ok_or_else(|| corrupt("magic"))?;
        let (version, rest) = rest.split_first().ok_or_else(|| corrupt("truncated"))?;
        if *version != FORMAT_VERSION {
            return Err(corrupt("version"));
        }
        let mut reader = Reader {
            bytes: rest,
            at: 0,
            strings: Vec::new(),
            depth: 0,
        };
        let count = reader.count()?;
        let mut strings = Vec::with_capacity(count);
        for _ in 0..count {
            let len = reader.count()?;
            let text = reader.take(len)?;
            strings.push(std::str::from_utf8(text).map_err(|_| corrupt("utf8"))?);
        }
        reader.strings = strings;
        let stub = Self::get(&mut reader)?;
        if reader.at != reader.bytes.len() {
            return Err(corrupt("trailing-bytes"));
        }
        Ok(stub)
    }
}

fn varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push((value as u8) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

#[derive(Default)]
struct Writer {
    body: Vec<u8>,
    table: Vec<String>,
    index: HashMap<String, u32>,
}

impl Writer {
    fn number(&mut self, value: u64) {
        varint(&mut self.body, value);
    }

    fn string(&mut self, text: &str) {
        let index = match self.index.get(text) {
            Some(index) => *index,
            None => {
                let index = self.table.len() as u32;
                self.table.push(text.to_string());
                self.index.insert(text.to_string(), index);
                index
            }
        };
        self.number(u64::from(index));
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    strings: Vec<&'a str>,
    depth: u32,
}

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Result<u8> {
        let byte = *self
            .bytes
            .get(self.at)
            .ok_or_else(|| corrupt("truncated"))?;
        self.at += 1;
        Ok(byte)
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        let end = self
            .at
            .checked_add(len)
            .filter(|end| *end <= self.bytes.len())
            .ok_or_else(|| corrupt("truncated"))?;
        let taken = &self.bytes[self.at..end];
        self.at = end;
        Ok(taken)
    }

    fn number(&mut self) -> Result<u64> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = self.byte()?;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(corrupt("varint"))
    }

    /// A count of things each taking a byte at least, so no more than the bytes left.
    fn count(&mut self) -> Result<usize> {
        usize::try_from(self.number()?)
            .ok()
            .filter(|count| *count <= self.bytes.len() - self.at)
            .ok_or_else(|| corrupt("count"))
    }

    fn string(&mut self) -> Result<String> {
        let index = usize::try_from(self.number()?).map_err(|_| corrupt("string"))?;
        self.strings
            .get(index)
            .map(|text| (*text).to_string())
            .ok_or_else(|| corrupt("string"))
    }

    fn tag(&mut self, count: u8) -> Result<u8> {
        let tag = self.byte()?;
        if tag < count {
            Ok(tag)
        } else {
            Err(corrupt("tag"))
        }
    }

    fn nested<T>(&mut self, read: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(corrupt("depth"));
        }
        let found = read(self);
        self.depth -= 1;
        found
    }
}

trait Codec: Sized {
    fn put(&self, w: &mut Writer);
    fn get(r: &mut Reader<'_>) -> Result<Self>;
}

impl Codec for u32 {
    fn put(&self, w: &mut Writer) {
        w.number(u64::from(*self));
    }

    fn get(r: &mut Reader<'_>) -> Result<Self> {
        u32::try_from(r.number()?).map_err(|_| corrupt("number"))
    }
}

impl Codec for bool {
    fn put(&self, w: &mut Writer) {
        w.body.push(u8::from(*self));
    }

    fn get(r: &mut Reader<'_>) -> Result<Self> {
        Ok(r.tag(2)? == 1)
    }
}

impl Codec for String {
    fn put(&self, w: &mut Writer) {
        w.string(self);
    }

    fn get(r: &mut Reader<'_>) -> Result<Self> {
        r.string()
    }
}

impl<T: Codec> Codec for Option<T> {
    fn put(&self, w: &mut Writer) {
        match self {
            None => w.body.push(0),
            Some(value) => {
                w.body.push(1);
                value.put(w);
            }
        }
    }

    fn get(r: &mut Reader<'_>) -> Result<Self> {
        Ok(match r.tag(2)? {
            0 => None,
            _ => Some(T::get(r)?),
        })
    }
}

impl<T: Codec> Codec for Vec<T> {
    fn put(&self, w: &mut Writer) {
        w.number(self.len() as u64);
        for item in self {
            item.put(w);
        }
    }

    fn get(r: &mut Reader<'_>) -> Result<Self> {
        let count = r.count()?;
        let mut items = Vec::with_capacity(count);
        for _ in 0..count {
            items.push(T::get(r)?);
        }
        Ok(items)
    }
}

impl<T: Codec> Codec for Box<T> {
    fn put(&self, w: &mut Writer) {
        (**self).put(w);
    }

    fn get(r: &mut Reader<'_>) -> Result<Self> {
        r.nested(|r| T::get(r).map(Box::new))
    }
}

impl<A: Codec, B: Codec> Codec for (A, B) {
    fn put(&self, w: &mut Writer) {
        self.0.put(w);
        self.1.put(w);
    }

    fn get(r: &mut Reader<'_>) -> Result<Self> {
        Ok((A::get(r)?, B::get(r)?))
    }
}

impl Codec for Modifiers {
    fn put(&self, w: &mut Writer) {
        self.0.put(w);
    }

    fn get(r: &mut Reader<'_>) -> Result<Self> {
        u32::get(r).map(Self)
    }
}

/// An enum of plain cases, written as its index in `ALL`.
macro_rules! cases {
    ($ty:ident) => {
        impl Codec for $ty {
            fn put(&self, w: &mut Writer) {
                let index = $ty::ALL.iter().position(|c| c == self).unwrap_or(0);
                w.body.push(index as u8);
            }

            fn get(r: &mut Reader<'_>) -> Result<Self> {
                Ok($ty::ALL[usize::from(r.tag($ty::ALL.len() as u8)?)])
            }
        }
    };
}

cases!(Primitive);
cases!(TypeKind);

/// A struct, written field after field in the order named.
macro_rules! record {
    ($ty:ident { $($field:ident),* $(,)? }) => {
        impl Codec for $ty {
            fn put(&self, w: &mut Writer) {
                $( self.$field.put(w); )*
            }

            fn get(r: &mut Reader<'_>) -> Result<Self> {
                r.nested(|r| Ok(Self { $( $field: Codec::get(r)?, )* }))
            }
        }
    };
}

record!(ClassRef {
    name,
    arguments,
    outer
});
record!(TypeParameter {
    name,
    bounds,
    annotations
});
record!(Annotation { name, arguments });
record!(TypeStub {
    kind,
    name,
    modifiers,
    annotations,
    type_parameters,
    extends,
    implements,
    permits,
    components,
    fields,
    methods,
    types,
    offset,
});
record!(ComponentStub {
    name,
    ty,
    annotations,
    offset
});
record!(FieldStub {
    name,
    modifiers,
    annotations,
    ty,
    initializer,
    offset
});
record!(MethodStub {
    name,
    modifiers,
    annotations,
    type_parameters,
    parameters,
    return_type,
    throws,
    default_value,
    offset,
});
record!(ParameterStub {
    name,
    ty,
    modifiers,
    annotations
});
record!(ImportStub {
    name,
    is_static,
    is_module,
    on_demand,
    offset
});
record!(ModuleStub {
    name,
    open,
    annotations,
    requires,
    exports,
    opens,
    uses,
    provides,
    offset,
});
record!(RequiresStub {
    module,
    transitive,
    is_static
});
record!(ExportsStub { package, to });
record!(FileStub {
    binary,
    package,
    package_annotations,
    imports,
    module,
    types,
});

impl Codec for TypeRef {
    fn put(&self, w: &mut Writer) {
        match self {
            Self::Primitive(p) => {
                w.body.push(0);
                p.put(w);
            }
            Self::Class(class) => {
                w.body.push(1);
                class.put(w);
            }
            Self::Variable(name) => {
                w.body.push(2);
                name.put(w);
            }
            Self::Array(element) => {
                w.body.push(3);
                element.put(w);
            }
            Self::Unknown => w.body.push(4),
        }
    }

    fn get(r: &mut Reader<'_>) -> Result<Self> {
        r.nested(|r| {
            Ok(match r.tag(5)? {
                0 => Self::Primitive(Primitive::get(r)?),
                1 => Self::Class(ClassRef::get(r)?),
                2 => Self::Variable(String::get(r)?),
                3 => Self::Array(Box::get(r)?),
                _ => Self::Unknown,
            })
        })
    }
}

impl Codec for TypeArgument {
    fn put(&self, w: &mut Writer) {
        match self {
            Self::Type(ty) => {
                w.body.push(0);
                ty.put(w);
            }
            Self::Any => w.body.push(1),
            Self::Extends(ty) => {
                w.body.push(2);
                ty.put(w);
            }
            Self::Super(ty) => {
                w.body.push(3);
                ty.put(w);
            }
        }
    }

    fn get(r: &mut Reader<'_>) -> Result<Self> {
        Ok(match r.tag(4)? {
            0 => Self::Type(TypeRef::get(r)?),
            1 => Self::Any,
            2 => Self::Extends(TypeRef::get(r)?),
            _ => Self::Super(TypeRef::get(r)?),
        })
    }
}

impl Codec for AnnotationValue {
    fn put(&self, w: &mut Writer) {
        match self {
            Self::Literal(text) => {
                w.body.push(0);
                text.put(w);
            }
            Self::Enum(ty, name) => {
                w.body.push(1);
                ty.put(w);
                name.put(w);
            }
            Self::Class(ty) => {
                w.body.push(2);
                ty.put(w);
            }
            Self::Annotation(annotation) => {
                w.body.push(3);
                annotation.put(w);
            }
            Self::Array(values) => {
                w.body.push(4);
                values.put(w);
            }
            Self::Expression(text) => {
                w.body.push(5);
                text.put(w);
            }
        }
    }

    fn get(r: &mut Reader<'_>) -> Result<Self> {
        r.nested(|r| {
            Ok(match r.tag(6)? {
                0 => Self::Literal(String::get(r)?),
                1 => Self::Enum(ClassRef::get(r)?, String::get(r)?),
                2 => Self::Class(TypeRef::get(r)?),
                3 => Self::Annotation(Annotation::get(r)?),
                4 => Self::Array(Vec::get(r)?),
                _ => Self::Expression(String::get(r)?),
            })
        })
    }
}
