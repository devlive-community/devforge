//! The constant pool.

use devforge_base::Result;

use crate::mutf8;
use crate::reader::{Reader, malformed};

/// An entry of the constant pool. References are indexes into the pool.
#[derive(Debug, Clone, PartialEq)]
pub enum Constant {
    /// The slot after a `long` or `double`, and slot 0.
    Unusable,
    Utf8(String),
    Integer(i32),
    Float(f32),
    Long(i64),
    Double(f64),
    Class(u16),
    String(u16),
    FieldRef(u16, u16),
    MethodRef(u16, u16),
    InterfaceMethodRef(u16, u16),
    NameAndType(u16, u16),
    MethodHandle(u8, u16),
    MethodType(u16),
    Dynamic(u16, u16),
    InvokeDynamic(u16, u16),
    Module(u16),
    Package(u16),
}

/// A constant value: what a field's `ConstantValue` or an annotation element holds.
#[derive(Debug, Clone, PartialEq)]
pub enum ConstantValue {
    Integer(i32),
    Float(f32),
    Long(i64),
    Double(f64),
    String(String),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ConstantPool {
    entries: Vec<Constant>,
}

impl ConstantPool {
    pub(crate) fn read(reader: &mut Reader<'_>) -> Result<Self> {
        let count = usize::from(reader.u2()?);
        let mut entries = Vec::with_capacity(count);
        entries.push(Constant::Unusable);
        while entries.len() < count {
            let tag = reader.u1()?;
            let entry = match tag {
                1 => {
                    let len = usize::from(reader.u2()?);
                    Constant::Utf8(mutf8::decode(reader.take(len)?)?)
                }
                3 => Constant::Integer(reader.u4()?.cast_signed()),
                4 => Constant::Float(f32::from_bits(reader.u4()?)),
                5 | 6 => {
                    let bits = (u64::from(reader.u4()?) << 32) | u64::from(reader.u4()?);
                    let entry = if tag == 5 {
                        Constant::Long(bits.cast_signed())
                    } else {
                        Constant::Double(f64::from_bits(bits))
                    };
                    entries.push(entry);
                    entries.push(Constant::Unusable);
                    continue;
                }
                7 => Constant::Class(reader.u2()?),
                8 => Constant::String(reader.u2()?),
                9 => Constant::FieldRef(reader.u2()?, reader.u2()?),
                10 => Constant::MethodRef(reader.u2()?, reader.u2()?),
                11 => Constant::InterfaceMethodRef(reader.u2()?, reader.u2()?),
                12 => Constant::NameAndType(reader.u2()?, reader.u2()?),
                15 => Constant::MethodHandle(reader.u1()?, reader.u2()?),
                16 => Constant::MethodType(reader.u2()?),
                17 => Constant::Dynamic(reader.u2()?, reader.u2()?),
                18 => Constant::InvokeDynamic(reader.u2()?, reader.u2()?),
                19 => Constant::Module(reader.u2()?),
                20 => Constant::Package(reader.u2()?),
                _ => return Err(malformed("constant-tag")),
            };
            entries.push(entry);
        }
        Ok(Self { entries })
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.len() <= 1
    }

    pub fn get(&self, index: u16) -> Result<&Constant> {
        match self.entries.get(usize::from(index)) {
            Some(Constant::Unusable) | None => Err(malformed("constant-index")),
            Some(entry) => Ok(entry),
        }
    }

    pub fn utf8(&self, index: u16) -> Result<&str> {
        match self.get(index)? {
            Constant::Utf8(text) => Ok(text),
            _ => Err(malformed("constant-kind")),
        }
    }

    /// The internal name of the class at `index` (`java/lang/String`, or an array descriptor).
    pub fn class_name(&self, index: u16) -> Result<&str> {
        match self.get(index)? {
            Constant::Class(name) => self.utf8(*name),
            _ => Err(malformed("constant-kind")),
        }
    }

    /// The class at `index`, none for index 0.
    pub fn optional_class_name(&self, index: u16) -> Result<Option<&str>> {
        if index == 0 {
            return Ok(None);
        }
        self.class_name(index).map(Some)
    }

    /// The name at `index` of a `Module` or `Package` entry.
    pub fn named(&self, index: u16) -> Result<&str> {
        match self.get(index)? {
            Constant::Module(name) | Constant::Package(name) => self.utf8(*name),
            _ => Err(malformed("constant-kind")),
        }
    }

    /// The constant value at `index`.
    pub fn value(&self, index: u16) -> Result<ConstantValue> {
        Ok(match self.get(index)? {
            Constant::Integer(v) => ConstantValue::Integer(*v),
            Constant::Float(v) => ConstantValue::Float(*v),
            Constant::Long(v) => ConstantValue::Long(*v),
            Constant::Double(v) => ConstantValue::Double(*v),
            Constant::String(text) => ConstantValue::String(self.utf8(*text)?.to_string()),
            _ => return Err(malformed("constant-kind")),
        })
    }
}
