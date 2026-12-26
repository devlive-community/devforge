//! The project's annotated types, those with given names and those below given classes, for plugins that read what frameworks make of annotations
//! (beans, entities, mappers): each type of the sources with a wanted annotation on it, on a
//! field, method, constructor, parameter or record component, described with its names
//! resolved. An annotation counts as wanted when it is, or when one of its meta-annotations
//! is, followed through every annotation type the project knows (its sources and the classes
//! they compile against): `@Service` is wanted when `@Component` is, as `@Service` carries it.
//!
//! Classes are named by binary name (`a.b.Outer$Inner`); types are written with their classes
//! so named (`java.util.List<a.b.User>`). Places are UTF-8 bytes of the name in its file;
//! members other plugins added (see [`SourceFile::with_members`]) have none.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use devforge_java_hir::{ItemTree, TypeId};
use devforge_java_resolve::{ClassPath, FileScope, Members, Resolution, binding_name};
use devforge_java_stubs::{Annotation, AnnotationValue, Modifiers, TypeRef};
use devforge_java_types::{Ty, TypeSystem, TypeVars};
use serde::Serialize;

use super::{Project, SourceFile};
use crate::augment::written;
use crate::javadoc::Described;

/// An annotation: its class, its meta-annotations (every annotation its class carries,
/// theirs too, without those of `java.lang.annotation`) and each element's value as Java
/// source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AnnotationModel {
    pub name: String,
    pub meta: Vec<String>,
    pub arguments: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeModel {
    pub name: String,
    pub path: PathBuf,
    pub start: Option<usize>,
    pub end: Option<usize>,
    /// `class`, `interface`, `enum`, `record` or `annotation`.
    pub kind: &'static str,
    pub modifiers: Vec<&'static str>,
    pub annotations: Vec<AnnotationModel>,
    /// Every supertype, nearest first.
    pub supertypes: Vec<String>,
    /// Those of them it names itself, `java.lang.Object` when it names none.
    pub direct: Vec<String>,
    /// The type as each class asked for (see [`Project::extending`]), written with its type
    /// arguments, by that class: `UserRepository` as `Repository` is `Repository<User, Long>`.
    #[serde(rename = "as", skip_serializing_if = "BTreeMap::is_empty")]
    pub seen_as: BTreeMap<String, String>,
    pub fields: Vec<VariableModel>,
    pub methods: Vec<MethodModel>,
    /// The class it is a member of.
    pub outer: Option<String>,
    /// The names of its type parameters.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub type_parameters: Vec<String>,
    /// The supertypes it names, written with their type arguments, when one has any.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub generic: Vec<String>,
    /// What its doc comment says.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub doc: String,
}

/// A field, parameter or record component.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VariableModel {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: String,
    pub modifiers: Vec<&'static str>,
    pub annotations: Vec<AnnotationModel>,
    pub start: Option<usize>,
    pub end: Option<usize>,
    /// What its doc comment says.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub doc: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MethodModel {
    pub name: String,
    pub constructor: bool,
    pub modifiers: Vec<&'static str>,
    pub annotations: Vec<AnnotationModel>,
    pub return_type: String,
    pub parameters: Vec<VariableModel>,
    pub start: Option<usize>,
    pub end: Option<usize>,
    /// What its doc comment says.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub doc: String,
    /// What its doc comment says of the result.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub returns: String,
}

fn modifiers(modifiers: Modifiers) -> Vec<&'static str> {
    [
        (Modifiers::PUBLIC, "public"),
        (Modifiers::PROTECTED, "protected"),
        (Modifiers::PRIVATE, "private"),
        (Modifiers::STATIC, "static"),
        (Modifiers::FINAL, "final"),
        (Modifiers::ABSTRACT, "abstract"),
        (Modifiers::DEFAULT, "default"),
    ]
    .into_iter()
    .filter(|(flag, _)| modifiers.has(*flag))
    .map(|(_, word)| word)
    .collect()
}

fn kind(kind: devforge_java_stubs::TypeKind) -> &'static str {
    use devforge_java_stubs::TypeKind;
    match kind {
        TypeKind::Class => "class",
        TypeKind::Interface => "interface",
        TypeKind::Enum => "enum",
        TypeKind::Record => "record",
        TypeKind::Annotation => "annotation",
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

/// What the doc comment `said` comes from says of parameter `name`.
fn of_parameter(said: &Described, name: &str) -> String {
    said.parameters
        .iter()
        .find(|(parameter, _)| parameter == name)
        .map_or_else(String::new, |(_, text)| text.clone())
}

/// Reads one file's types for [`Project::annotated`].
struct Reader<'a> {
    project: &'a Project,
    file: &'a SourceFile,
    scope: FileScope<'a, devforge_java_resolve::ClassSet>,
    meta: &'a mut HashMap<String, Vec<String>>,
}

impl Reader<'_> {
    fn tree(&self) -> &ItemTree {
        &self.file.tree
    }

    /// Every meta-annotation of the annotation class `binary`.
    fn meta_of(&mut self, binary: &str) -> Vec<String> {
        if let Some(found) = self.meta.get(binary) {
            return found.clone();
        }
        // Cycles (`@Documented` carries itself) end at the first visit.
        self.meta.insert(binary.to_string(), Vec::new());
        let mut found = Vec::new();
        let mut pending = vec![binary.to_string()];
        let mut seen = HashSet::from([binary.to_string()]);
        while let Some(next) = pending.pop() {
            let Some(info) = self.project.classes.class(&next) else {
                continue;
            };
            for name in &info.annotations {
                if name.starts_with("java.lang.annotation.") || !seen.insert(name.clone()) {
                    continue;
                }
                found.push(name.clone());
                pending.push(name.clone());
            }
        }
        self.meta.insert(binary.to_string(), found.clone());
        found
    }

    /// A name no class known goes by: the class a single-type import of the file names so
    /// (`Service` of `import a.b.Service;`), else the name as written. The classes a project
    /// compiles against may not be read yet.
    fn imported(&self, written: &str) -> String {
        let (first, rest) = written
            .split_once('.')
            .map_or((written, None), |(a, b)| (a, Some(b)));
        let found = self.file.tree.imports.iter().find(|import| {
            !import.is_static
                && !import.on_demand
                && !import.is_module
                && import.name.rsplit('.').next() == Some(first)
        });
        match (found, rest) {
            (Some(import), None) => import.name.clone(),
            (Some(import), Some(rest)) => format!("{}${}", import.name, rest.replace('.', "$")),
            (None, _) => written.to_string(),
        }
    }

    fn annotations(&mut self, list: &[Annotation], at: Option<TypeId>) -> Vec<AnnotationModel> {
        list.iter()
            .map(|annotation| {
                let name = match self.scope.resolve(&annotation.name, at, &[]) {
                    Resolution::Class(binary) => binary,
                    _ => self.imported(&annotation.name),
                };
                AnnotationModel {
                    meta: self.meta_of(&name),
                    name,
                    arguments: annotation
                        .arguments
                        .iter()
                        .map(|(key, value)| (key.clone(), value_text(value)))
                        .collect(),
                }
            })
            .collect()
    }

    /// Whether type `id` carries an annotation `wanted` takes, before describing it.
    fn carries(&mut self, id: TypeId, wanted: &dyn Fn(&str) -> bool) -> bool {
        let tree = &self.file.tree;
        let item = &tree[id];
        let mut lists: Vec<(&[Annotation], Option<TypeId>)> = vec![(&item.annotations, item.outer)];
        lists.extend(
            item.fields
                .iter()
                .map(|&f| (&tree[f].annotations[..], Some(id))),
        );
        lists.extend(
            item.components
                .iter()
                .map(|&c| (&tree[c].annotations[..], Some(id))),
        );
        for &m in &item.methods {
            lists.push((&tree[m].annotations, Some(id)));
            lists.extend(
                tree[m]
                    .parameters
                    .iter()
                    .map(|p| (&p.annotations[..], Some(id))),
            );
        }
        let lists: Vec<(Vec<Annotation>, Option<TypeId>)> = lists
            .into_iter()
            .filter(|(l, _)| !l.is_empty())
            .map(|(l, at)| (l.to_vec(), at))
            .collect();
        lists.into_iter().any(|(list, at)| {
            self.annotations(&list, at)
                .iter()
                .any(|a| wanted(&a.name) || a.meta.iter().any(|m| wanted(m)))
        })
    }

    fn ty(&self, ty: &TypeRef, at: TypeId, params: &[String]) -> String {
        written(&self.scope.resolve_type(ty, Some(at), params).ty)
    }

    /// Where the name of the item `ast` is.
    fn place(&self, ast: Option<devforge_java_hir::AstId>) -> (Option<usize>, Option<usize>) {
        let range = ast
            .and_then(|ast| self.file.map.get(ast))
            .and_then(|(kind, range)| binding_name(&self.file.root, kind, range));
        (
            range.map(|r| r.start().into()),
            range.map(|r| r.end().into()),
        )
    }

    /// What the doc comment of the declaration named there says.
    fn described(&self, (start, end): (Option<usize>, Option<usize>)) -> Described {
        // Most files that say something of nothing are passed over at once.
        if !self.file.text.contains("/**") {
            return Described::default();
        }
        start
            .zip(end)
            .and_then(|(start, end)| super::hover::described(self.file, start, end))
            .unwrap_or_default()
    }

    fn type_model(&mut self, id: TypeId) -> TypeModel {
        let tree = self.file.tree.clone();
        let item = &tree[id];
        let binary = self.scope.binary_name(id);
        let (start, end) = self.place(item.ast);
        let said = self.described((start, end));
        let own: Vec<String> = item
            .type_parameters
            .iter()
            .map(|p| p.name.clone())
            .collect();
        let mut fields = Vec::new();
        for &f in &item.fields {
            let field = &tree[f];
            let (start, end) = self.place(field.ast);
            fields.push(VariableModel {
                name: field.name.clone(),
                ty: self.ty(&field.ty, id, &own),
                modifiers: modifiers(field.modifiers),
                annotations: self.annotations(&field.annotations, Some(id)),
                start,
                end,
                doc: self.described((start, end)).text,
            });
        }
        for &c in &item.components {
            let component = &tree[c];
            let (start, end) = self.place(component.ast);
            fields.push(VariableModel {
                name: component.name.clone(),
                ty: self.ty(&component.ty, id, &own),
                modifiers: vec!["private", "final"],
                annotations: self.annotations(&component.annotations, Some(id)),
                start,
                end,
                doc: of_parameter(&said, &component.name),
            });
        }
        let mut methods = Vec::new();
        for &m in &item.methods {
            let method = &tree[m];
            let mut params = own.clone();
            params.extend(method.type_parameters.iter().map(|p| p.name.clone()));
            let (start, end) = self.place(method.ast);
            let said = self.described((start, end));
            let mut parameters = Vec::new();
            for parameter in &method.parameters {
                parameters.push(VariableModel {
                    name: parameter.name.clone().unwrap_or_default(),
                    ty: self.ty(&parameter.ty, id, &params),
                    modifiers: Vec::new(),
                    annotations: self.annotations(&parameter.annotations, Some(id)),
                    start: None,
                    end: None,
                    doc: of_parameter(&said, parameter.name.as_deref().unwrap_or_default()),
                });
            }
            methods.push(MethodModel {
                name: method.name.clone(),
                constructor: method.modifiers.has(Modifiers::CONSTRUCTOR),
                modifiers: modifiers(method.modifiers),
                annotations: self.annotations(&method.annotations, Some(id)),
                return_type: self.ty(&method.return_type, id, &params),
                parameters,
                start,
                end,
                doc: said.text,
                returns: said.returns,
            });
        }
        let mut generic: Vec<String> = item
            .extends
            .iter()
            .chain(&item.implements)
            .map(|ty| self.ty(ty, id, &own))
            .collect();
        if !generic.iter().any(|ty| ty.contains('<')) {
            generic.clear();
        }
        TypeModel {
            generic,
            doc: said.text,
            type_parameters: own,
            supertypes: Members::new(&self.project.classes).ancestors(&binary),
            direct: Members::new(&self.project.classes).supertypes(&binary),
            seen_as: BTreeMap::new(),
            outer: item.outer.map(|outer| self.scope.binary_name(outer)),
            name: binary,
            path: self.file.path.clone(),
            start,
            end,
            kind: kind(item.kind),
            modifiers: modifiers(item.modifiers),
            annotations: self.annotations(&item.annotations, item.outer),
            fields,
            methods,
        }
    }
}

impl Project {
    /// [`Project::annotated`] with `file` as it is now, which may be newer than the project's
    /// copy of it or not in the project yet.
    pub fn annotated_as_of(
        &self,
        file: &SourceFile,
        wanted: &dyn Fn(&str) -> bool,
    ) -> Vec<TypeModel> {
        self.as_of(file, |project| project.annotated(wanted))
    }

    /// The types of the sources that carry an annotation `wanted` takes (by binary name),
    /// themselves or on a member or parameter, directly or by a meta-annotation.
    pub fn annotated(&self, wanted: &dyn Fn(&str) -> bool) -> Vec<TypeModel> {
        let mut meta = HashMap::new();
        let mut found = Vec::new();
        for file in &self.files {
            // Files with no annotation at all are passed over unread.
            if !file.text.contains('@') {
                continue;
            }
            let mut reader = Reader {
                project: self,
                file,
                scope: FileScope::new(&file.tree, &self.classes),
                meta: &mut meta,
            };
            let ids: Vec<TypeId> = reader
                .tree()
                .types()
                .filter(|(_, item)| item.ast.is_some())
                .map(|(id, _)| id)
                .collect();
            for id in ids {
                if reader.carries(id, wanted) {
                    found.push(reader.type_model(id));
                }
            }
        }
        found
    }

    /// [`Project::extending`] with `file` as it is now.
    pub fn extending_as_of(&self, file: &SourceFile, classes: &[String]) -> Vec<TypeModel> {
        self.as_of(file, |project| project.extending(classes))
    }

    /// The types of the sources below a class or interface among `classes` (binary names), with
    /// their type arguments for it (see [`TypeModel::seen_as`]).
    pub fn extending(&self, classes: &[String]) -> Vec<TypeModel> {
        let vars = TypeVars::new();
        let generics = TypeSystem::new(&self.classes, &vars);
        let mut meta = HashMap::new();
        let mut found = Vec::new();
        for file in &self.files {
            // Files that name no supertype at all are passed over unread.
            if !file.text.contains("extends") && !file.text.contains("implements") {
                continue;
            }
            let mut reader = Reader {
                project: self,
                file,
                scope: FileScope::new(&file.tree, &self.classes),
                meta: &mut meta,
            };
            let ids: Vec<TypeId> = reader
                .tree()
                .types()
                .filter(|(_, item)| item.ast.is_some())
                .map(|(id, _)| id)
                .collect();
            for id in ids {
                let binary = reader.scope.binary_name(id);
                let above = Members::new(&self.classes).ancestors(&binary);
                let seen_as: BTreeMap<String, String> = classes
                    .iter()
                    .filter(|class| above.contains(class))
                    .map(|class| {
                        let seen = generics.as_super(&Ty::class(&binary), class);
                        let written = seen.map_or_else(|| class.clone(), |ty| ty.to_string());
                        (class.clone(), written)
                    })
                    .collect();
                if !seen_as.is_empty() {
                    let mut model = reader.type_model(id);
                    model.seen_as = seen_as;
                    found.push(model);
                }
            }
        }
        found
    }

    /// [`Project::named`] with `file` as it is now.
    pub fn named_as_of(&self, file: &SourceFile, names: &[String]) -> Vec<TypeModel> {
        self.as_of(file, |project| project.named(names))
    }

    /// The types of the sources with binary names among `names`, in no set order.
    pub fn named(&self, names: &[String]) -> Vec<TypeModel> {
        let wanted: HashSet<&str> = names.iter().map(String::as_str).collect();
        // Most files are passed over by the simple names, before their scope is made.
        let simple: HashSet<&str> = names
            .iter()
            .map(|n| n.rsplit(['.', '$']).next().unwrap_or(n))
            .collect();
        let mut meta = HashMap::new();
        let mut found = Vec::new();
        for file in &self.files {
            let ids: Vec<TypeId> = file
                .tree
                .types()
                .filter(|(_, item)| item.ast.is_some() && simple.contains(item.name.as_str()))
                .map(|(id, _)| id)
                .collect();
            if ids.is_empty() {
                continue;
            }
            let mut reader = Reader {
                project: self,
                file,
                scope: FileScope::new(&file.tree, &self.classes),
                meta: &mut meta,
            };
            for id in ids {
                if wanted.contains(reader.scope.binary_name(id).as_str()) {
                    found.push(reader.type_model(id));
                }
            }
        }
        found
    }

    /// The types of the sources that are no members of others, by package, both by name: the
    /// binary name of each and its file.
    pub fn packages(&self) -> BTreeMap<String, Vec<(String, PathBuf)>> {
        let mut found: BTreeMap<String, Vec<(String, PathBuf)>> = BTreeMap::new();
        for file in &self.files {
            let scope = FileScope::new(&file.tree, &self.classes);
            for (id, item) in file.tree.types() {
                if item.ast.is_none() || item.outer.is_some() {
                    continue;
                }
                let binary = scope.binary_name(id);
                let package = binary.rsplit_once('.').map_or("", |(package, _)| package);
                let types = found.entry(package.to_string()).or_default();
                types.push((binary, file.path.clone()));
            }
        }
        for types in found.values_mut() {
            types.sort();
        }
        found
    }
}

#[cfg(test)]
#[path = "model_test.rs"]
mod tests;
