//! Stubs of class files. A top-level class gives a stub holding its member types too, read
//! from their own class files; member, local and anonymous classes give none of their own.
//! Synthetic members, bridges and static initializers are left out; parameters the compiler
//! adds (an inner class's outer instance, an enum's name and ordinal) are dropped when the
//! method has no generic signature to tell the declared ones.

use std::collections::HashSet;

use devforge_base::Result;
use devforge_jvm_api::classfile::{
    self, Access, ClassFile, ConstantValue, ElementValue, JavaType, Member,
};

use crate::model::*;

/// Member types nested deeper than this are left out.
const MAX_NESTING: usize = 32;

/// The stub of the class file `bytes`, none when it is not a top-level class, module or
/// package descriptor. `nested` gives the bytes of a member class by its internal name
/// (`java/util/Map$Entry`), none when it is not at hand.
pub fn binary_stub(
    bytes: &[u8],
    nested: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Result<Option<FileStub>> {
    let class = ClassFile::parse(bytes)?;
    let (package, simple) = match class.name.rsplit_once('/') {
        Some((package, simple)) => (Some(package.replace('/', ".")), simple),
        None => (None, class.name.as_str()),
    };
    let mut stub = FileStub {
        binary: true,
        package,
        ..FileStub::default()
    };
    if class.access.has(Access::MODULE) {
        stub.package = None;
        stub.module = class
            .attributes
            .module
            .as_ref()
            .map(|m| module_stub(m, &class));
        return Ok(Some(stub));
    }
    if simple == "package-info" {
        stub.package_annotations = annotations(&class.attributes);
        return Ok(Some(stub));
    }
    let nested_itself = class
        .attributes
        .inner_classes
        .iter()
        .any(|c| c.inner == class.name)
        || class.attributes.enclosing_method.is_some();
    if nested_itself || class.access.has(Access::SYNTHETIC) {
        return Ok(None);
    }
    let mut seen = HashSet::from([class.name.clone()]);
    stub.types.push(type_stub(
        &class,
        simple,
        class.access,
        nested,
        &mut seen,
        0,
    ));
    Ok(Some(stub))
}

/// The binary name of an internal name: `java/util/Map$Entry` is `java.util.Map$Entry`.
fn binary_name(internal: &str) -> String {
    internal.replace('/', ".")
}

fn type_stub(
    class: &ClassFile,
    simple: &str,
    access: Access,
    nested: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
    seen: &mut HashSet<String>,
    depth: usize,
) -> TypeStub {
    let attributes = &class.attributes;
    let kind = if access.has(Access::ANNOTATION) {
        TypeKind::Annotation
    } else if access.has(Access::INTERFACE) {
        TypeKind::Interface
    } else if access.has(Access::ENUM) && class.super_name.as_deref() == Some("java/lang/Enum") {
        TypeKind::Enum
    } else if attributes.record.is_some() {
        TypeKind::Record
    } else {
        TypeKind::Class
    };
    let mut stub = TypeStub::new(kind, simple);
    stub.modifiers = modifiers(access, attributes);
    if !attributes.permitted_subclasses.is_empty() {
        stub.modifiers = stub.modifiers.with(Modifiers::SEALED);
    }
    stub.annotations = annotations(attributes);
    let signature = attributes
        .signature
        .as_deref()
        .and_then(|s| classfile::class_signature(s).ok());
    let (superclass, interfaces) = match signature {
        Some(signature) => {
            stub.type_parameters = type_parameters(&signature.type_parameters);
            (
                Some(class_type(&signature.superclass)),
                signature.interfaces.iter().map(class_type).collect(),
            )
        }
        None => (
            class.super_name.as_deref().map(named),
            class
                .interfaces
                .iter()
                .map(|i| named(i))
                .collect::<Vec<_>>(),
        ),
    };
    if kind == TypeKind::Interface || kind == TypeKind::Annotation {
        stub.extends = interfaces;
    } else {
        stub.extends = superclass.into_iter().collect();
        stub.implements = interfaces;
    }
    stub.permits = attributes
        .permitted_subclasses
        .iter()
        .map(|p| named(p))
        .collect();
    if let Some(components) = &attributes.record {
        for component in components {
            stub.components.push(ComponentStub {
                name: component.name.clone(),
                ty: member_type(&component.descriptor, &component.attributes),
                annotations: annotations(&component.attributes),
                offset: None,
            });
        }
    }
    for field in &class.fields {
        if field.access.has(Access::SYNTHETIC) {
            continue;
        }
        stub.fields.push(field_stub(field));
    }
    let inner_instance = depth > 0 && !access.has(Access::STATIC) && kind == TypeKind::Class;
    for method in &class.methods {
        let bridge = method.access.has(Access::BRIDGE) && !method.access.has(Access::STATIC);
        if method.access.has(Access::SYNTHETIC) || bridge || method.name == "<clinit>" {
            continue;
        }
        let added = if method.name != "<init>" || method.attributes.signature.is_some() {
            0
        } else if kind == TypeKind::Enum {
            2
        } else {
            usize::from(inner_instance)
        };
        stub.methods.push(method_stub(method, simple, kind, added));
    }
    if depth < MAX_NESTING {
        for inner in &attributes.inner_classes {
            let member = inner.outer.as_deref() == Some(class.name.as_str());
            let Some(name) = inner.name.as_deref().filter(|_| member) else {
                continue;
            };
            if inner.access.has(Access::SYNTHETIC) || !seen.insert(inner.inner.clone()) {
                continue;
            }
            let Some(bytes) = nested(&inner.inner) else {
                continue;
            };
            let Ok(member_class) = ClassFile::parse(&bytes) else {
                continue;
            };
            stub.types.push(type_stub(
                &member_class,
                name,
                inner.access,
                nested,
                seen,
                depth + 1,
            ));
        }
    }
    stub
}

fn modifiers(access: Access, attributes: &classfile::Attributes) -> Modifiers {
    let flags = [
        (Access::PUBLIC, Modifiers::PUBLIC),
        (Access::PROTECTED, Modifiers::PROTECTED),
        (Access::PRIVATE, Modifiers::PRIVATE),
        (Access::STATIC, Modifiers::STATIC),
        (Access::FINAL, Modifiers::FINAL),
        (Access::SYNTHETIC, Modifiers::SYNTHETIC),
    ];
    let mut found = 0;
    for (flag, modifier) in flags {
        if access.has(flag) {
            found |= modifier;
        }
    }
    // Interfaces are abstract by definition: the flag says nothing of their declaration.
    if access.has(Access::ABSTRACT) && !access.has(Access::INTERFACE) {
        found |= Modifiers::ABSTRACT;
    }
    if attributes.deprecated {
        found |= Modifiers::DEPRECATED;
    }
    Modifiers(found)
}

fn field_stub(field: &Member) -> FieldStub {
    let mut modifiers = modifiers(field.access, &field.attributes);
    for (flag, modifier) in [
        (Access::BRIDGE, Modifiers::VOLATILE),
        (Access::VARARGS, Modifiers::TRANSIENT),
        (Access::ENUM, Modifiers::ENUM_CONSTANT),
    ] {
        if field.access.has(flag) {
            modifiers = modifiers.with(modifier);
        }
    }
    FieldStub {
        name: field.name.clone(),
        modifiers,
        annotations: annotations(&field.attributes),
        ty: member_type(&field.descriptor, &field.attributes),
        initializer: field
            .attributes
            .constant_value
            .as_ref()
            .map(|value| literal(value, field.descriptor.as_bytes().first().copied())),
        offset: None,
    }
}

fn method_stub(method: &Member, class_name: &str, kind: TypeKind, added: usize) -> MethodStub {
    let attributes = &method.attributes;
    let mut modifiers = modifiers(method.access, attributes);
    for (flag, modifier) in [
        (Access::SYNCHRONIZED, Modifiers::SYNCHRONIZED),
        (Access::VARARGS, Modifiers::VARARGS),
        (Access::NATIVE, Modifiers::NATIVE),
        (Access::STRICT, Modifiers::STRICTFP),
    ] {
        if method.access.has(flag) {
            modifiers = modifiers.with(modifier);
        }
    }
    let interface = matches!(kind, TypeKind::Interface | TypeKind::Annotation);
    if method.access.has(Access::ABSTRACT) {
        modifiers = modifiers.with(Modifiers::ABSTRACT);
    } else if interface && !method.access.has(Access::STATIC) && !method.access.has(Access::PRIVATE)
    {
        modifiers = modifiers.with(Modifiers::DEFAULT);
    }
    let constructor = method.name == "<init>";
    if constructor {
        modifiers = modifiers.with(Modifiers::CONSTRUCTOR);
    }
    let signature = attributes
        .signature
        .as_deref()
        .and_then(|s| classfile::method_signature(s).ok());
    let (type_parameters, mut types, return_type, throws) = match signature {
        Some(signature) => (
            type_parameters(&signature.type_parameters),
            signature.parameters.iter().map(java_type).collect(),
            java_type(&signature.return_type),
            if signature.throws.is_empty() {
                attributes.exceptions.iter().map(|e| named(e)).collect()
            } else {
                signature.throws.iter().map(java_type).collect()
            },
        ),
        None => match classfile::method_descriptor(&method.descriptor) {
            Ok(descriptor) => (
                Vec::new(),
                descriptor
                    .parameters
                    .iter()
                    .map(java_type)
                    .collect::<Vec<_>>(),
                java_type(&descriptor.return_type),
                attributes.exceptions.iter().map(|e| named(e)).collect(),
            ),
            Err(_) => (Vec::new(), Vec::new(), TypeRef::Unknown, Vec::new()),
        },
    };
    // The names of `MethodParameters` count the parameters the compiler added.
    let mut names: Vec<Option<String>> = attributes
        .parameters
        .iter()
        .map(|p| p.name.clone())
        .collect();
    if names.len() == types.len() + added || (names.len() > types.len() && added == 0) {
        names.drain(..names.len() - types.len());
    }
    let skip = added.min(types.len());
    if names.len() == types.len() {
        names.drain(..skip.min(names.len()));
    }
    types.drain(..skip);
    let count = types.len();
    let parameter_annotations =
        |lists: &Vec<Vec<classfile::Annotation>>, i: usize| -> Vec<Annotation> {
            // Lists for fewer parameters than the method has are for its last ones.
            let offset = count.saturating_sub(lists.len());
            i.checked_sub(offset)
                .and_then(|i| lists.get(i))
                .map(|list| list.iter().map(annotation).collect())
                .unwrap_or_default()
        };
    let parameters = types
        .into_iter()
        .enumerate()
        .map(|(i, ty)| {
            let mut annotations =
                parameter_annotations(&attributes.visible_parameter_annotations, i);
            annotations.extend(parameter_annotations(
                &attributes.invisible_parameter_annotations,
                i,
            ));
            let final_ = attributes
                .parameters
                .get(i + attributes.parameters.len().saturating_sub(count))
                .is_some_and(|p| p.access.has(Access::FINAL));
            ParameterStub {
                name: names.get(i).cloned().flatten(),
                ty,
                modifiers: Modifiers(if final_ { Modifiers::FINAL } else { 0 }),
                annotations,
            }
        })
        .collect();
    MethodStub {
        name: if constructor {
            class_name.to_string()
        } else {
            method.name.clone()
        },
        modifiers,
        annotations: annotations(attributes),
        type_parameters,
        parameters,
        return_type: if constructor {
            TypeRef::Primitive(Primitive::Void)
        } else {
            return_type
        },
        throws,
        default_value: attributes.annotation_default.as_ref().map(element_value),
        offset: None,
    }
}

/// The type of a field or record component: from its signature when it has one that reads.
fn member_type(descriptor: &str, attributes: &classfile::Attributes) -> TypeRef {
    let signature = attributes
        .signature
        .as_deref()
        .and_then(|s| classfile::field_signature(s).ok());
    match signature {
        Some(ty) => java_type(&ty),
        None => classfile::field_descriptor(descriptor)
            .map(|ty| java_type(&ty))
            .unwrap_or(TypeRef::Unknown),
    }
}

fn named(internal: &str) -> TypeRef {
    TypeRef::Class(ClassRef::named(binary_name(internal)))
}

fn java_type(ty: &JavaType) -> TypeRef {
    match ty {
        JavaType::Base(base) => TypeRef::Primitive(match base {
            classfile::BaseType::Boolean => Primitive::Boolean,
            classfile::BaseType::Byte => Primitive::Byte,
            classfile::BaseType::Short => Primitive::Short,
            classfile::BaseType::Char => Primitive::Char,
            classfile::BaseType::Int => Primitive::Int,
            classfile::BaseType::Long => Primitive::Long,
            classfile::BaseType::Float => Primitive::Float,
            classfile::BaseType::Double => Primitive::Double,
            classfile::BaseType::Void => Primitive::Void,
        }),
        JavaType::Class(class) => class_type(class),
        JavaType::Variable(name) => TypeRef::Variable(name.clone()),
        JavaType::Array(element) => TypeRef::Array(Box::new(java_type(element))),
    }
}

/// A class type of a signature: its segments join into the binary name, and a segment with
/// type arguments before the last becomes the outer type.
fn class_type(class: &classfile::ClassType) -> TypeRef {
    let mut name = String::new();
    let mut outer: Option<Box<ClassRef>> = None;
    let count = class.segments.len();
    for (i, segment) in class.segments.iter().enumerate() {
        if i == 0 {
            name = binary_name(&segment.name);
        } else {
            name = format!("{name}${}", segment.name);
        }
        let arguments: Vec<TypeArgument> = segment.arguments.iter().map(type_argument).collect();
        if i + 1 == count {
            return TypeRef::Class(ClassRef {
                name,
                arguments,
                outer,
            });
        }
        if !arguments.is_empty() {
            outer = Some(Box::new(ClassRef {
                name: name.clone(),
                arguments,
                outer: outer.take(),
            }));
        }
    }
    TypeRef::Unknown
}

fn type_argument(arg: &classfile::TypeArgument) -> TypeArgument {
    match arg {
        classfile::TypeArgument::Any => TypeArgument::Any,
        classfile::TypeArgument::Exact(ty) => TypeArgument::Type(java_type(ty)),
        classfile::TypeArgument::Extends(ty) => TypeArgument::Extends(java_type(ty)),
        classfile::TypeArgument::Super(ty) => TypeArgument::Super(java_type(ty)),
    }
}

fn type_parameters(params: &[classfile::TypeParameter]) -> Vec<TypeParameter> {
    params
        .iter()
        .map(|p| TypeParameter {
            name: p.name.clone(),
            bounds: p
                .class_bound
                .iter()
                .chain(&p.interface_bounds)
                .map(java_type)
                .collect(),
            annotations: Vec::new(),
        })
        .collect()
}

fn annotations(attributes: &classfile::Attributes) -> Vec<Annotation> {
    attributes
        .visible_annotations
        .iter()
        .chain(&attributes.invisible_annotations)
        .map(annotation)
        .collect()
}

/// The binary name of the class of a field descriptor (`Ljava/lang/Deprecated;`).
fn descriptor_name(descriptor: &str) -> String {
    match classfile::field_descriptor(descriptor) {
        Ok(JavaType::Class(class)) => binary_name(&class.internal_name()),
        _ => descriptor.to_string(),
    }
}

fn annotation(annotation: &classfile::Annotation) -> Annotation {
    Annotation {
        name: descriptor_name(&annotation.type_descriptor),
        arguments: annotation
            .elements
            .iter()
            .map(|(name, value)| (name.clone(), element_value(value)))
            .collect(),
    }
}

fn element_value(value: &ElementValue) -> AnnotationValue {
    match value {
        ElementValue::Constant(tag, constant) => {
            AnnotationValue::Literal(literal(constant, Some(*tag)))
        }
        ElementValue::Enum {
            type_descriptor,
            name,
        } => AnnotationValue::Enum(
            ClassRef::named(descriptor_name(type_descriptor)),
            name.clone(),
        ),
        ElementValue::Class(descriptor) => AnnotationValue::Class(if descriptor == "V" {
            TypeRef::Primitive(Primitive::Void)
        } else {
            classfile::field_descriptor(descriptor)
                .map(|ty| java_type(&ty))
                .unwrap_or(TypeRef::Unknown)
        }),
        ElementValue::Annotation(nested) => AnnotationValue::Annotation(annotation(nested)),
        ElementValue::Array(values) => {
            AnnotationValue::Array(values.iter().map(element_value).collect())
        }
    }
}

/// A constant as a Java literal; `kind` is the descriptor letter of its type, which tells a
/// `boolean` or `char` from the integer it is stored as.
pub(crate) fn literal(value: &ConstantValue, kind: Option<u8>) -> String {
    match value {
        ConstantValue::Integer(v) => match kind {
            Some(b'Z') => (*v != 0).to_string(),
            Some(b'C') => {
                let unit = u16::try_from(*v).unwrap_or(0xfffd);
                let mut text = String::from("'");
                escape(&mut text, unit, '\'');
                text.push('\'');
                text
            }
            _ => v.to_string(),
        },
        ConstantValue::Long(v) => format!("{v}L"),
        ConstantValue::Float(v) => {
            if v.is_nan() {
                "0.0f / 0.0f".into()
            } else if v.is_infinite() {
                if *v > 0.0 {
                    "1.0f / 0.0f"
                } else {
                    "-1.0f / 0.0f"
                }
                .into()
            } else {
                format!("{v:?}f")
            }
        }
        ConstantValue::Double(v) => {
            if v.is_nan() {
                "0.0d / 0.0".into()
            } else if v.is_infinite() {
                if *v > 0.0 { "1.0 / 0.0" } else { "-1.0 / 0.0" }.into()
            } else {
                format!("{v:?}")
            }
        }
        ConstantValue::String(text) => {
            let mut literal = String::from("\"");
            for unit in text.encode_utf16() {
                escape(&mut literal, unit, '"');
            }
            literal.push('"');
            literal
        }
    }
}

/// Appends a UTF-16 unit as Java writes it in a literal quoted by `quote`.
fn escape(out: &mut String, unit: u16, quote: char) {
    match unit {
        0x08 => out.push_str("\\b"),
        0x09 => out.push_str("\\t"),
        0x0a => out.push_str("\\n"),
        0x0c => out.push_str("\\f"),
        0x0d => out.push_str("\\r"),
        0x5c => out.push_str("\\\\"),
        _ if u32::from(unit) == u32::from(quote) => {
            out.push('\\');
            out.push(quote);
        }
        0x20..=0x7e => out.push(char::from(unit as u8)),
        _ => out.push_str(&format!("\\u{unit:04x}")),
    }
}

fn module_stub(module: &classfile::Module, class: &ClassFile) -> ModuleStub {
    const OPEN: u16 = 0x0020;
    const TRANSITIVE: u16 = 0x0020;
    const STATIC_PHASE: u16 = 0x0040;
    // A `requires java.base` nobody wrote, and directives the compiler made up.
    const MANDATED: u16 = 0x8000;
    const SYNTHETIC: u16 = 0x1000;
    let written = |access: Access| !access.has(MANDATED) && !access.has(SYNTHETIC);
    let exports = |list: &[classfile::Exports]| -> Vec<ExportsStub> {
        list.iter()
            .filter(|e| written(e.access))
            .map(|e| ExportsStub {
                package: e.package.replace('/', "."),
                to: e.to.clone(),
            })
            .collect()
    };
    ModuleStub {
        name: module.name.clone(),
        open: module.access.has(OPEN),
        annotations: annotations(&class.attributes),
        requires: module
            .requires
            .iter()
            .filter(|r| written(r.access))
            .map(|r| RequiresStub {
                module: r.module.clone(),
                transitive: r.access.has(TRANSITIVE),
                is_static: r.access.has(STATIC_PHASE),
            })
            .collect(),
        exports: exports(&module.exports),
        opens: exports(&module.opens),
        uses: module.uses.iter().map(|u| binary_name(u)).collect(),
        provides: module
            .provides
            .iter()
            .map(|(service, with)| {
                (
                    binary_name(service),
                    with.iter().map(|w| binary_name(w)).collect(),
                )
            })
            .collect(),
        offset: None,
    }
}

#[cfg(test)]
#[path = "binary_test.rs"]
mod tests;
