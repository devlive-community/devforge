//! Members a file does not declare but its classes have, such as those annotations generate
//! when it compiles (getters, builders, loggers). Plugins say which they are: the IDE asks them
//! with a description of the file's annotated types ([`SourceFile::augment_request`]) and they
//! answer the members of each as Java declarations ([`TypeMembers`]), written with the names
//! the file uses; [`SourceFile::with_members`] adds them to the file's items, so every
//! question about the file sees them. They are nowhere in the text: going to one finds nothing.

use std::collections::BTreeMap;
use std::path::PathBuf;

use devforge_java_hir::ItemTree;
use devforge_java_stubs::{
    Annotation, AnnotationValue, Modifiers, TypeArgument, TypeKind, TypeRef, TypeStub, parse_stub,
    source_stub,
};
use serde::{Deserialize, Serialize};

use crate::navigate::SourceFile;

/// What a plugin is told of a file to augment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AugmentRequest {
    pub path: PathBuf,
    pub package: Option<String>,
    /// As written after `import`: `java.util.List`, `java.util.*`, `static a.B.c`.
    pub imports: Vec<String>,
    /// Its types with a wanted annotation on them or their fields.
    pub types: Vec<TypeView>,
}

/// A type of the file: its name inside the file (`Outer.Inner`), what it is and declares.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeView {
    pub name: String,
    /// `class`, `interface`, `enum`, `record` or `annotation`.
    pub kind: &'static str,
    pub modifiers: Vec<&'static str>,
    pub annotations: Vec<AnnotationView>,
    /// As written: `T`, `K extends Comparable<K>`.
    pub type_parameters: Vec<String>,
    /// The superclass as written, for a class that names one.
    pub superclass: Option<String>,
    pub fields: Vec<FieldView>,
    /// A record's components.
    pub components: Vec<FieldView>,
    pub methods: Vec<MethodView>,
    /// Its member types' simple names.
    pub types: Vec<String>,
}

/// A field or record component.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FieldView {
    pub name: String,
    /// As written: `List<String>`, `int[]`.
    #[serde(rename = "type")]
    pub ty: String,
    pub modifiers: Vec<&'static str>,
    pub annotations: Vec<AnnotationView>,
    /// Whether it is given a value where declared; known for final fields (any initializer)
    /// and constants, false for other fields.
    pub initialized: bool,
}

/// A method or constructor, for telling whether one is declared already.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MethodView {
    pub name: String,
    /// Parameter types as written.
    pub parameters: Vec<String>,
    pub modifiers: Vec<&'static str>,
    pub constructor: bool,
}

/// An annotation as written: its name (`Getter`, `lombok.Getter`) and each element's value as
/// Java source (`value` for `@A(x)`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AnnotationView {
    pub name: String,
    pub arguments: BTreeMap<String, String>,
}

/// What a plugin answers for one type: its name inside the file and the Java declarations of
/// the members it has besides those the file declares.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TypeMembers {
    pub name: String,
    pub members: String,
}

/// The class the members are read in.
const WRAPPER: &str = "DevforgeAugmented";

/// A type as written in the file.
pub fn written(ty: &TypeRef) -> String {
    match ty {
        TypeRef::Primitive(primitive) => primitive.keyword().to_string(),
        TypeRef::Class(class) => {
            let mut text = match &class.outer {
                Some(outer) => format!(
                    "{}.{}",
                    written(&TypeRef::Class((**outer).clone())),
                    class.name
                ),
                None => class.name.clone(),
            };
            if !class.arguments.is_empty() {
                let arguments: Vec<String> = class
                    .arguments
                    .iter()
                    .map(|argument| match argument {
                        TypeArgument::Type(ty) => written(ty),
                        TypeArgument::Any => "?".to_string(),
                        TypeArgument::Extends(ty) => format!("? extends {}", written(ty)),
                        TypeArgument::Super(ty) => format!("? super {}", written(ty)),
                    })
                    .collect();
                text.push('<');
                text.push_str(&arguments.join(", "));
                text.push('>');
            }
            text
        }
        TypeRef::Variable(name) => name.clone(),
        TypeRef::Array(element) => format!("{}[]", written(element)),
        TypeRef::Unknown => "Object".to_string(),
    }
}

fn value_text(value: &AnnotationValue) -> String {
    match value {
        AnnotationValue::Literal(text) | AnnotationValue::Expression(text) => text.clone(),
        AnnotationValue::Enum(class, name) => format!("{}.{name}", class.name),
        AnnotationValue::Class(ty) => format!("{}.class", written(ty)),
        AnnotationValue::Annotation(annotation) => format!("@{}", annotation.name),
        AnnotationValue::Array(values) => {
            let items: Vec<String> = values.iter().map(value_text).collect();
            format!("{{{}}}", items.join(", "))
        }
    }
}

fn annotations(list: &[Annotation]) -> Vec<AnnotationView> {
    list.iter()
        .map(|annotation| AnnotationView {
            name: annotation.name.clone(),
            arguments: annotation
                .arguments
                .iter()
                .map(|(name, value)| (name.clone(), value_text(value)))
                .collect(),
        })
        .collect()
}

fn modifiers(modifiers: Modifiers) -> Vec<&'static str> {
    [
        (Modifiers::PUBLIC, "public"),
        (Modifiers::PROTECTED, "protected"),
        (Modifiers::PRIVATE, "private"),
        (Modifiers::STATIC, "static"),
        (Modifiers::FINAL, "final"),
        (Modifiers::ABSTRACT, "abstract"),
        (Modifiers::TRANSIENT, "transient"),
        (Modifiers::VOLATILE, "volatile"),
    ]
    .into_iter()
    .filter(|(flag, _)| modifiers.has(*flag))
    .map(|(_, word)| word)
    .collect()
}

fn kind(kind: TypeKind) -> &'static str {
    match kind {
        TypeKind::Class => "class",
        TypeKind::Interface => "interface",
        TypeKind::Enum => "enum",
        TypeKind::Record => "record",
        TypeKind::Annotation => "annotation",
    }
}

/// The simple name of an annotation as written.
fn simple(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

fn view(name: String, ty: &TypeStub) -> TypeView {
    TypeView {
        name,
        kind: kind(ty.kind),
        modifiers: modifiers(ty.modifiers),
        annotations: annotations(&ty.annotations),
        type_parameters: ty
            .type_parameters
            .iter()
            .map(|parameter| {
                if parameter.bounds.is_empty() {
                    parameter.name.clone()
                } else {
                    let bounds: Vec<String> = parameter.bounds.iter().map(written).collect();
                    format!("{} extends {}", parameter.name, bounds.join(" & "))
                }
            })
            .collect(),
        superclass: (ty.kind == TypeKind::Class)
            .then(|| ty.extends.first().map(written))
            .flatten(),
        fields: ty
            .fields
            .iter()
            .filter(|field| !field.modifiers.has(Modifiers::ENUM_CONSTANT))
            .map(|field| FieldView {
                name: field.name.clone(),
                ty: written(&field.ty),
                modifiers: modifiers(field.modifiers),
                annotations: annotations(&field.annotations),
                initialized: field.initializer.is_some(),
            })
            .collect(),
        components: ty
            .components
            .iter()
            .map(|component| FieldView {
                name: component.name.clone(),
                ty: written(&component.ty),
                modifiers: Vec::new(),
                annotations: annotations(&component.annotations),
                initialized: false,
            })
            .collect(),
        methods: ty
            .methods
            .iter()
            .map(|method| MethodView {
                name: method.name.clone(),
                parameters: method.parameters.iter().map(|p| written(&p.ty)).collect(),
                modifiers: modifiers(method.modifiers),
                constructor: method.modifiers.has(Modifiers::CONSTRUCTOR),
            })
            .collect(),
        types: ty.types.iter().map(|member| member.name.clone()).collect(),
    }
}

/// Clears where declarations are: added members are in no text.
fn unplaced(mut ty: TypeStub) -> TypeStub {
    ty.offset = None;
    for field in &mut ty.fields {
        field.offset = None;
    }
    for method in &mut ty.methods {
        method.offset = None;
    }
    for component in &mut ty.components {
        component.offset = None;
    }
    ty.types = ty.types.into_iter().map(unplaced).collect();
    ty
}

/// The type `path` (`Outer.Inner`) among `types`.
fn find<'a>(types: &'a mut [TypeStub], path: &str) -> Option<&'a mut TypeStub> {
    let (first, rest) = path
        .split_once('.')
        .map_or((path, None), |(a, b)| (a, Some(b)));
    let ty = types.iter_mut().find(|ty| ty.name == first)?;
    match rest {
        Some(rest) => find(&mut ty.types, rest),
        None => Some(ty),
    }
}

/// Adds the members of `members` (Java declarations) to `ty`, but for those it declares.
fn add(ty: &mut TypeStub, members: &str) {
    let parsed = parse_stub(&format!("class {WRAPPER} {{\n{members}\n}}"), WRAPPER);
    let Some(wrapper) = parsed.types.into_iter().next() else {
        return;
    };
    let wrapper = unplaced(wrapper);
    for field in wrapper.fields {
        if !ty.fields.iter().any(|f| f.name == field.name) {
            ty.fields.push(field);
        }
    }
    for mut method in wrapper.methods {
        if method.modifiers.has(Modifiers::CONSTRUCTOR) {
            method.name.clone_from(&ty.name);
        }
        let declared = ty.methods.iter().any(|m| {
            m.name == method.name
                && m.parameters.len() == method.parameters.len()
                && m.parameters
                    .iter()
                    .zip(&method.parameters)
                    .all(|(a, b)| written(&a.ty) == written(&b.ty))
        });
        if !declared {
            ty.methods.push(method);
        }
    }
    for member in wrapper.types {
        if !ty.types.iter().any(|t| t.name == member.name) {
            ty.types.push(member);
        }
    }
}

impl SourceFile {
    /// What to tell plugins of this file: its types with an annotation whose simple name
    /// `wanted` takes on them or on their fields; `None` when it has none.
    pub fn augment_request(&self, wanted: &dyn Fn(&str) -> bool) -> Option<AugmentRequest> {
        let stub = source_stub(self.root(), &self.stem());
        let mut types = Vec::new();
        for (name, ty) in stub.all_types() {
            let annotated = ty.annotations.iter().any(|a| wanted(simple(&a.name)))
                || ty
                    .fields
                    .iter()
                    .flat_map(|f| &f.annotations)
                    .chain(ty.components.iter().flat_map(|c| &c.annotations))
                    .any(|a| wanted(simple(&a.name)));
            if annotated {
                let inner = match &stub.package {
                    Some(package) => name
                        .strip_prefix(&format!("{package}."))
                        .unwrap_or(&name)
                        .to_string(),
                    None => name.clone(),
                };
                types.push(view(inner, ty));
            }
        }
        if types.is_empty() {
            return None;
        }
        let imports = stub
            .imports
            .iter()
            .map(|import| {
                let mut text = String::new();
                if import.is_static {
                    text.push_str("static ");
                }
                text.push_str(&import.name);
                if import.on_demand {
                    text.push_str(".*");
                }
                text
            })
            .collect();
        Some(AugmentRequest {
            path: self.path.clone(),
            package: stub.package.clone(),
            imports,
            types,
        })
    }

    /// This file with the members of `additions` in its types besides those it declares.
    pub fn with_members(&self, additions: &[TypeMembers]) -> SourceFile {
        if additions.is_empty() {
            return self.clone();
        }
        let mut stub = source_stub(self.root(), &self.stem());
        for addition in additions {
            if let Some(ty) = find(&mut stub.types, &addition.name) {
                add(ty, &addition.members);
            }
        }
        self.with_tree(ItemTree::from_stub(stub, self.map()))
    }
}

#[cfg(test)]
#[path = "augment_test.rs"]
mod tests;
