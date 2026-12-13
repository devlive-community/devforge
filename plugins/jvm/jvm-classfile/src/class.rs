//! A class file: its header, members and the attributes that describe what it declares. Code
//! and other attributes about the bytecode are skipped.

use devforge_base::Result;

use crate::constant::{ConstantPool, ConstantValue};
use crate::reader::{Reader, malformed};

const MAGIC: u32 = 0xCAFE_BABE;

/// The access and property flags of a class, member or parameter (JVMS tables 4.1-B, 4.5-A,
/// 4.6-A, 4.7.6-A).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Access(pub u16);

impl Access {
    pub const PUBLIC: u16 = 0x0001;
    pub const PRIVATE: u16 = 0x0002;
    pub const PROTECTED: u16 = 0x0004;
    pub const STATIC: u16 = 0x0008;
    pub const FINAL: u16 = 0x0010;
    /// `ACC_SUPER` of a class, `ACC_SYNCHRONIZED` of a method, `ACC_OPEN` of a module.
    pub const SYNCHRONIZED: u16 = 0x0020;
    /// `ACC_VOLATILE` of a field, `ACC_BRIDGE` of a method.
    pub const BRIDGE: u16 = 0x0040;
    /// `ACC_TRANSIENT` of a field, `ACC_VARARGS` of a method.
    pub const VARARGS: u16 = 0x0080;
    pub const NATIVE: u16 = 0x0100;
    pub const INTERFACE: u16 = 0x0200;
    pub const ABSTRACT: u16 = 0x0400;
    pub const STRICT: u16 = 0x0800;
    pub const SYNTHETIC: u16 = 0x1000;
    pub const ANNOTATION: u16 = 0x2000;
    pub const ENUM: u16 = 0x4000;
    /// `ACC_MODULE` of a class, `ACC_MANDATED` of a parameter or module directive.
    pub const MODULE: u16 = 0x8000;

    pub fn has(self, flag: u16) -> bool {
        self.0 & flag != 0
    }
}

/// An annotation: its type (a field descriptor, `Ljava/lang/Deprecated;`) and its elements.
#[derive(Debug, Clone, PartialEq)]
pub struct Annotation {
    pub type_descriptor: String,
    pub elements: Vec<(String, ElementValue)>,
}

/// The value of an annotation element.
#[derive(Debug, Clone, PartialEq)]
pub enum ElementValue {
    /// A constant, with its kind (`B`, `C`, `D`, `F`, `I`, `J`, `S`, `Z` or `s`): a `boolean`
    /// or `char` is an integer.
    Constant(u8, ConstantValue),
    Enum {
        type_descriptor: String,
        name: String,
    },
    /// A class literal, by its return descriptor (`Ljava/lang/String;`, `V`).
    Class(String),
    Annotation(Annotation),
    Array(Vec<ElementValue>),
}

/// An entry of `InnerClasses`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InnerClass {
    pub inner: String,
    pub outer: Option<String>,
    /// None for an anonymous class.
    pub name: Option<String>,
    pub access: Access,
}

/// `EnclosingMethod`: the class around a local or anonymous class, and the method if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnclosingMethod {
    pub class: String,
    /// Name and descriptor.
    pub method: Option<(String, String)>,
}

/// An entry of `MethodParameters`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parameter {
    pub name: Option<String>,
    pub access: Access,
}

/// A component of a record.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordComponent {
    pub name: String,
    pub descriptor: String,
    pub attributes: Attributes,
}

/// A `requires` of a module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Requires {
    pub module: String,
    pub access: Access,
    pub version: Option<String>,
}

/// An `exports` or `opens` of a module, to the modules named or to all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exports {
    pub package: String,
    pub access: Access,
    pub to: Vec<String>,
}

/// The `Module` attribute of `module-info.class`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Module {
    pub name: String,
    pub access: Access,
    pub version: Option<String>,
    pub requires: Vec<Requires>,
    pub exports: Vec<Exports>,
    pub opens: Vec<Exports>,
    pub uses: Vec<String>,
    /// Each service with its implementations.
    pub provides: Vec<(String, Vec<String>)>,
}

/// The attributes of a class, field, method or record component that tell what it declares;
/// each is empty or none when absent.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Attributes {
    pub signature: Option<String>,
    pub deprecated: bool,
    pub synthetic: bool,
    pub visible_annotations: Vec<Annotation>,
    pub invisible_annotations: Vec<Annotation>,
    // A class's.
    pub source_file: Option<String>,
    pub inner_classes: Vec<InnerClass>,
    pub enclosing_method: Option<EnclosingMethod>,
    pub nest_host: Option<String>,
    pub nest_members: Vec<String>,
    pub permitted_subclasses: Vec<String>,
    pub record: Option<Vec<RecordComponent>>,
    pub module: Option<Module>,
    pub module_packages: Vec<String>,
    // A field's.
    pub constant_value: Option<ConstantValue>,
    // A method's.
    pub exceptions: Vec<String>,
    pub annotation_default: Option<ElementValue>,
    pub parameters: Vec<Parameter>,
    pub visible_parameter_annotations: Vec<Vec<Annotation>>,
    pub invisible_parameter_annotations: Vec<Vec<Annotation>>,
}

/// A field or a method.
#[derive(Debug, Clone, PartialEq)]
pub struct Member {
    pub access: Access,
    pub name: String,
    pub descriptor: String,
    pub attributes: Attributes,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClassFile {
    pub minor_version: u16,
    pub major_version: u16,
    pub access: Access,
    /// The internal name (`java/util/Map$Entry`).
    pub name: String,
    pub super_name: Option<String>,
    pub interfaces: Vec<String>,
    pub fields: Vec<Member>,
    pub methods: Vec<Member>,
    pub attributes: Attributes,
}

impl ClassFile {
    /// The class file of `bytes`; `classfile.malformed` (`reason`) when they are not one.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut reader = Reader::new(bytes);
        if reader.u4()? != MAGIC {
            return Err(malformed("magic"));
        }
        let minor_version = reader.u2()?;
        let major_version = reader.u2()?;
        let pool = ConstantPool::read(&mut reader)?;
        let access = Access(reader.u2()?);
        let name = pool.class_name(reader.u2()?)?.to_string();
        let super_name = pool.optional_class_name(reader.u2()?)?.map(str::to_string);
        let count = reader.u2()?;
        let mut interfaces = Vec::with_capacity(usize::from(count));
        for _ in 0..count {
            interfaces.push(pool.class_name(reader.u2()?)?.to_string());
        }
        let fields = members(&mut reader, &pool)?;
        let methods = members(&mut reader, &pool)?;
        let attributes = attributes(&mut reader, &pool)?;
        if !reader.is_empty() {
            return Err(malformed("trailing-bytes"));
        }
        Ok(Self {
            minor_version,
            major_version,
            access,
            name,
            super_name,
            interfaces,
            fields,
            methods,
            attributes,
        })
    }
}

fn members(reader: &mut Reader<'_>, pool: &ConstantPool) -> Result<Vec<Member>> {
    let count = reader.u2()?;
    let mut found = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        let access = Access(reader.u2()?);
        let name = pool.utf8(reader.u2()?)?.to_string();
        let descriptor = pool.utf8(reader.u2()?)?.to_string();
        let attributes = attributes(reader, pool)?;
        found.push(Member {
            access,
            name,
            descriptor,
            attributes,
        });
    }
    Ok(found)
}

fn attributes(reader: &mut Reader<'_>, pool: &ConstantPool) -> Result<Attributes> {
    let mut found = Attributes::default();
    let count = reader.u2()?;
    for _ in 0..count {
        let name = pool.utf8(reader.u2()?)?;
        let len = reader.len4()?;
        let mut body = Reader::new(reader.take(len)?);
        let body = &mut body;
        match name {
            "Signature" => found.signature = Some(pool.utf8(body.u2()?)?.to_string()),
            "Deprecated" => found.deprecated = true,
            "Synthetic" => found.synthetic = true,
            "SourceFile" => found.source_file = Some(pool.utf8(body.u2()?)?.to_string()),
            "RuntimeVisibleAnnotations" => found.visible_annotations = annotations(body, pool)?,
            "RuntimeInvisibleAnnotations" => {
                found.invisible_annotations = annotations(body, pool)?;
            }
            "RuntimeVisibleParameterAnnotations" => {
                found.visible_parameter_annotations = parameter_annotations(body, pool)?;
            }
            "RuntimeInvisibleParameterAnnotations" => {
                found.invisible_parameter_annotations = parameter_annotations(body, pool)?;
            }
            "InnerClasses" => {
                for _ in 0..body.u2()? {
                    found.inner_classes.push(InnerClass {
                        inner: pool.class_name(body.u2()?)?.to_string(),
                        outer: pool.optional_class_name(body.u2()?)?.map(str::to_string),
                        name: optional_utf8(pool, body.u2()?)?,
                        access: Access(body.u2()?),
                    });
                }
            }
            "EnclosingMethod" => {
                let class = pool.class_name(body.u2()?)?.to_string();
                let method = match body.u2()? {
                    0 => None,
                    index => match pool.get(index)? {
                        crate::Constant::NameAndType(name, descriptor) => Some((
                            pool.utf8(*name)?.to_string(),
                            pool.utf8(*descriptor)?.to_string(),
                        )),
                        _ => return Err(malformed("constant-kind")),
                    },
                };
                found.enclosing_method = Some(EnclosingMethod { class, method });
            }
            "NestHost" => found.nest_host = Some(pool.class_name(body.u2()?)?.to_string()),
            "NestMembers" => found.nest_members = class_list(body, pool)?,
            "PermittedSubclasses" => found.permitted_subclasses = class_list(body, pool)?,
            "Record" => {
                let mut components = Vec::new();
                for _ in 0..body.u2()? {
                    components.push(RecordComponent {
                        name: pool.utf8(body.u2()?)?.to_string(),
                        descriptor: pool.utf8(body.u2()?)?.to_string(),
                        attributes: attributes(body, pool)?,
                    });
                }
                found.record = Some(components);
            }
            "Module" => found.module = Some(module(body, pool)?),
            "ModulePackages" => {
                for _ in 0..body.u2()? {
                    found
                        .module_packages
                        .push(pool.named(body.u2()?)?.to_string());
                }
            }
            "ConstantValue" => found.constant_value = Some(pool.value(body.u2()?)?),
            "Exceptions" => found.exceptions = class_list(body, pool)?,
            "AnnotationDefault" => found.annotation_default = Some(element_value(body, pool, 0)?),
            "MethodParameters" => {
                for _ in 0..body.u1()? {
                    found.parameters.push(Parameter {
                        name: optional_utf8(pool, body.u2()?)?,
                        access: Access(body.u2()?),
                    });
                }
            }
            // Code, line numbers, stack maps and the like say nothing of declarations.
            _ => {}
        }
    }
    Ok(found)
}

fn optional_utf8(pool: &ConstantPool, index: u16) -> Result<Option<String>> {
    if index == 0 {
        return Ok(None);
    }
    Ok(Some(pool.utf8(index)?.to_string()))
}

fn class_list(body: &mut Reader<'_>, pool: &ConstantPool) -> Result<Vec<String>> {
    let count = body.u2()?;
    let mut found = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        found.push(pool.class_name(body.u2()?)?.to_string());
    }
    Ok(found)
}

fn module(body: &mut Reader<'_>, pool: &ConstantPool) -> Result<Module> {
    let name = pool.named(body.u2()?)?.to_string();
    let access = Access(body.u2()?);
    let version = optional_utf8(pool, body.u2()?)?;
    let mut requires = Vec::new();
    for _ in 0..body.u2()? {
        requires.push(Requires {
            module: pool.named(body.u2()?)?.to_string(),
            access: Access(body.u2()?),
            version: optional_utf8(pool, body.u2()?)?,
        });
    }
    let mut exports_and_opens = [Vec::new(), Vec::new()];
    for list in &mut exports_and_opens {
        for _ in 0..body.u2()? {
            let package = pool.named(body.u2()?)?.to_string();
            let access = Access(body.u2()?);
            let mut to = Vec::new();
            for _ in 0..body.u2()? {
                to.push(pool.named(body.u2()?)?.to_string());
            }
            list.push(Exports {
                package,
                access,
                to,
            });
        }
    }
    let [exports, opens] = exports_and_opens;
    let uses = class_list(body, pool)?;
    let mut provides = Vec::new();
    for _ in 0..body.u2()? {
        let service = pool.class_name(body.u2()?)?.to_string();
        provides.push((service, class_list(body, pool)?));
    }
    Ok(Module {
        name,
        access,
        version,
        requires,
        exports,
        opens,
        uses,
        provides,
    })
}

fn annotations(body: &mut Reader<'_>, pool: &ConstantPool) -> Result<Vec<Annotation>> {
    let count = body.u2()?;
    let mut found = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        found.push(annotation(body, pool, 0)?);
    }
    Ok(found)
}

fn parameter_annotations(
    body: &mut Reader<'_>,
    pool: &ConstantPool,
) -> Result<Vec<Vec<Annotation>>> {
    let count = body.u1()?;
    let mut found = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        found.push(annotations(body, pool)?);
    }
    Ok(found)
}

/// Annotations nested deeper are refused.
const MAX_DEPTH: usize = 64;

fn annotation(body: &mut Reader<'_>, pool: &ConstantPool, depth: usize) -> Result<Annotation> {
    if depth > MAX_DEPTH {
        return Err(malformed("annotation-depth"));
    }
    let type_descriptor = pool.utf8(body.u2()?)?.to_string();
    let count = body.u2()?;
    let mut elements = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        let name = pool.utf8(body.u2()?)?.to_string();
        elements.push((name, element_value(body, pool, depth + 1)?));
    }
    Ok(Annotation {
        type_descriptor,
        elements,
    })
}

fn element_value(body: &mut Reader<'_>, pool: &ConstantPool, depth: usize) -> Result<ElementValue> {
    if depth > MAX_DEPTH {
        return Err(malformed("annotation-depth"));
    }
    let tag = body.u1()?;
    Ok(match tag {
        b'B' | b'C' | b'D' | b'F' | b'I' | b'J' | b'S' | b'Z' => {
            ElementValue::Constant(tag, pool.value(body.u2()?)?)
        }
        // A string's index is of its UTF-8 entry, not of a `String` entry.
        b's' => ElementValue::Constant(
            tag,
            ConstantValue::String(pool.utf8(body.u2()?)?.to_string()),
        ),
        b'e' => ElementValue::Enum {
            type_descriptor: pool.utf8(body.u2()?)?.to_string(),
            name: pool.utf8(body.u2()?)?.to_string(),
        },
        b'c' => ElementValue::Class(pool.utf8(body.u2()?)?.to_string()),
        b'@' => ElementValue::Annotation(annotation(body, pool, depth + 1)?),
        b'[' => {
            let count = body.u2()?;
            let mut values = Vec::with_capacity(usize::from(count));
            for _ in 0..count {
                values.push(element_value(body, pool, depth + 1)?);
            }
            ElementValue::Array(values)
        }
        _ => return Err(malformed("element-tag")),
    })
}
