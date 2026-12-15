//! Type and call hierarchies.
//!
//! A type hierarchy starts at the class at the offset (else the class the offset is in); under a
//! class are its direct supertypes, or the classes of the sources that extend or implement it
//! directly. A call hierarchy starts at the method or constructor at the offset (else the one
//! the offset is in); under a method are the methods whose bodies call it, each with its calls,
//! or the methods of the sources its body calls. A call outside any method (a field's
//! initializer, an initializer block) is the class's.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use devforge_java_resolve::{ClassPath, top_level_of};
use devforge_java_stubs::{MethodStub, Modifiers, TypeKind, TypeRef};
use devforge_java_syntax::kinds::{
    ANNOTATION_TYPE_DECL, ARGUMENTS, CLASS_DECL, CLASS_TYPE, COMPACT_CONSTRUCTOR_DECL,
    CONSTRUCTOR_CALL, CONSTRUCTOR_DECL, ENUM_DECL, IDENT, INTERFACE_DECL, METHOD_CALL, METHOD_DECL,
    NAME, NEW_EXPR, RECORD_DECL, SUPER_KW, THIS_KW,
};
use devforge_syntax::{NodeOrToken, SyntaxNode, SyntaxToken};

use super::complete::type_text;
use super::{Declared, Place, Project, SourceFile, ident_at, place};

const METHODS: [devforge_syntax::SyntaxKind; 3] =
    [METHOD_DECL, CONSTRUCTOR_DECL, COMPACT_CONSTRUCTOR_DECL];
const TYPES: [devforge_syntax::SyntaxKind; 5] = [
    CLASS_DECL,
    INTERFACE_DECL,
    ENUM_DECL,
    RECORD_DECL,
    ANNOTATION_TYPE_DECL,
];

/// One node of a hierarchy: a class, or a method of a class.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HierarchyNode {
    pub name: String,
    /// `class`, `interface`, `enum`, `record`, `annotation`, `method` or `constructor`.
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Its name where it is declared, in the sources.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<usize>,
    /// The calls that make it a caller or a callee.
    #[serde(default, skip_serializing_if = "Vec::is_empty", skip_deserializing)]
    pub calls: Vec<Place>,
    /// The class, by binary name.
    pub class: String,
    /// The method, by its place among the class's methods.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<usize>,
}

impl Project {
    /// The class at `offset` (in bytes) of `file`, else the class the offset is in, as the top
    /// of its type hierarchy.
    pub fn type_hierarchy(&self, file: &SourceFile, offset: usize) -> Vec<HierarchyNode> {
        self.as_of(file, |project| {
            let class = project
                .symbols(file, offset)
                .into_iter()
                .find_map(|symbol| match symbol {
                    Declared::Class(class) => Some(class),
                    _ => None,
                })
                .or_else(|| project.enclosing_class(file, offset));
            class
                .map(|class| project.class_node(&class))
                .into_iter()
                .collect()
        })
    }

    /// The method or constructor at `offset` of `file`, else the one the offset is in, as the top
    /// of its call hierarchy.
    pub fn call_hierarchy(&self, file: &SourceFile, offset: usize) -> Vec<HierarchyNode> {
        self.as_of(file, |project| {
            let method = project
                .symbols(file, offset)
                .into_iter()
                .find_map(|symbol| match symbol {
                    Declared::Method(owner, at) => Some((owner, at)),
                    _ => None,
                })
                .or_else(|| {
                    let token = ident_at(&file.root, offset).or_else(|| token_at(file, offset))?;
                    let decl = token
                        .parent()
                        .ancestors()
                        .find(|n| METHODS.contains(&n.kind()))?;
                    project.method_of(file, &decl)
                });
            method
                .and_then(|(owner, at)| project.method_node(&owner, at))
                .into_iter()
                .collect()
        })
    }

    /// What is in `direction` of `node`: `supertypes` or `subtypes` of a class, `incoming` (the
    /// callers) or `outgoing` (the callees) of a method.
    pub fn hierarchy_children(&self, node: &HierarchyNode, direction: &str) -> Vec<HierarchyNode> {
        match (direction, node.method) {
            ("supertypes", _) => self.supertype_nodes(&node.class),
            ("subtypes", _) => self.subtype_nodes(&node.class),
            ("incoming", Some(at)) => self.callers(&node.class, at),
            ("outgoing", Some(at)) => self.callees(&node.class, at),
            _ => Vec::new(),
        }
    }

    fn class_node(&self, binary: &str) -> HierarchyNode {
        let info = self.classes.class(binary);
        let kind = match info.as_ref().map(|i| i.kind) {
            Some(TypeKind::Interface) => "interface",
            Some(TypeKind::Annotation) => "annotation",
            Some(TypeKind::Enum) => "enum",
            Some(TypeKind::Record) => "record",
            _ => "class",
        };
        let (container, simple) = split_name(binary);
        let at = self.class_place(binary);
        HierarchyNode {
            name: simple,
            kind: kind.to_string(),
            detail: (!container.is_empty()).then_some(container),
            path: at.as_ref().map(|p| p.path.clone()),
            start: at.as_ref().map(|p| p.start),
            end: at.as_ref().map(|p| p.end),
            calls: Vec::new(),
            class: binary.to_string(),
            method: None,
        }
    }

    fn method_node(&self, owner: &str, at: usize) -> Option<HierarchyNode> {
        let method = self.method(owner, at)?;
        let constructor = method.modifiers.has(Modifiers::CONSTRUCTOR);
        let (_, simple) = split_name(owner);
        let place = self.method_place(owner, &method);
        Some(HierarchyNode {
            name: format!("{}({})", method.name, parameter_types(&method)),
            kind: if constructor { "constructor" } else { "method" }.to_string(),
            detail: Some(simple),
            path: place.as_ref().map(|p| p.path.clone()),
            start: place.as_ref().map(|p| p.start),
            end: place.as_ref().map(|p| p.end),
            calls: Vec::new(),
            class: owner.to_string(),
            method: Some(at),
        })
    }

    fn supertype_nodes(&self, binary: &str) -> Vec<HierarchyNode> {
        let Some(info) = self.classes.class(binary) else {
            return Vec::new();
        };
        info.superclass
            .iter()
            .chain(&info.interfaces)
            .filter_map(|ty| match ty {
                TypeRef::Class(class) => Some(self.class_node(&class.name)),
                _ => None,
            })
            .collect()
    }

    fn subtype_nodes(&self, binary: &str) -> Vec<HierarchyNode> {
        let mut found: Vec<String> = self
            .declared
            .keys()
            .filter(|sub| {
                self.classes.class(sub).is_some_and(|info| {
                    info.superclass
                        .iter()
                        .chain(&info.interfaces)
                        .any(|ty| matches!(ty, TypeRef::Class(c) if c.name == binary))
                })
            })
            .cloned()
            .collect();
        found.sort();
        found.iter().map(|sub| self.class_node(sub)).collect()
    }

    /// The methods (or classes, for calls outside methods) whose code calls method `at` of
    /// `owner`, each with its calls.
    fn callers(&self, owner: &str, at: usize) -> Vec<HierarchyNode> {
        let Some(method) = self.method(owner, at) else {
            return Vec::new();
        };
        let sites = if method.modifiers.has(Modifiers::CONSTRUCTOR) {
            self.constructor_calls(owner, at)
        } else {
            self.method_calls(owner, &method)
        };
        let mut grouped = Grouped::default();
        for (source, token) in sites {
            let caller = token
                .parent()
                .ancestors()
                .find(|n| METHODS.contains(&n.kind()))
                .and_then(|decl| self.method_of(&source, &decl))
                .and_then(|(class, at): (String, usize)| self.method_node(&class, at))
                .or_else(|| {
                    let decl = token
                        .parent()
                        .ancestors()
                        .find(|n| TYPES.contains(&n.kind()))?;
                    Some(self.class_node(&self.class_of(&source, &decl)?))
                });
            if let (Some(caller), Some(call)) = (caller, place(&source, token.text_range())) {
                grouped.add(caller, call);
            }
        }
        let mut nodes = grouped.nodes();
        for node in &mut nodes {
            node.calls
                .sort_by(|a, b| (&a.path, a.start).cmp(&(&b.path, b.start)));
        }
        nodes.sort_by(|a, b| {
            let first = |n: &HierarchyNode| n.calls.first().map(|c| (c.path.clone(), c.start));
            first(a).cmp(&first(b))
        });
        nodes
    }

    /// The names that call `method` of `owner`: its usages that are not declarations.
    fn method_calls(
        &self,
        owner: &str,
        method: &MethodStub,
    ) -> Vec<(Arc<SourceFile>, SyntaxToken)> {
        let Some(declared) = self.method_place(owner, method) else {
            return Vec::new();
        };
        let Some(file) = self.file(&declared.path).cloned() else {
            return Vec::new();
        };
        self.usages_in(&file, declared.start)
            .into_iter()
            .filter_map(|usage| {
                let source = self.file(&usage.path)?.clone();
                let token = ident_at(&source.root, usage.start)?;
                let declares = token
                    .parent()
                    .parent()
                    .is_some_and(|n| METHODS.contains(&n.kind()));
                (!declares).then_some((source, token))
            })
            .collect()
    }

    /// What calls constructor `at` of `owner`: the class's name in each `new` of it, and the
    /// `this` or `super` of each `this(…)` or `super(…)` of it.
    fn constructor_calls(&self, owner: &str, at: usize) -> Vec<(Arc<SourceFile>, SyntaxToken)> {
        let mut found = Vec::new();
        let Some(declared) = self.class_place(owner) else {
            return found;
        };
        let Some(file) = self.file(&declared.path).cloned() else {
            return found;
        };
        for usage in self.usages_in(&file, declared.start) {
            let Some(source) = self.file(&usage.path).cloned() else {
                continue;
            };
            let Some(token) = ident_at(&source.root, usage.start) else {
                continue;
            };
            let Some(new) = made_by(&token) else {
                continue;
            };
            if self.constructor_of(owner, argument_count(&new)) == Some(at) {
                found.push((source, token));
            }
        }
        // `this(…)` in the class, `super(…)` in its direct subclasses.
        let mut classes = vec![owner.to_string()];
        classes.extend(self.subtype_nodes(owner).into_iter().map(|n| n.class));
        let mut files: Vec<Arc<SourceFile>> = Vec::new();
        for class in &classes {
            let Some(source) = self
                .class_place(class)
                .and_then(|p| self.file(&p.path).cloned())
            else {
                continue;
            };
            if !files.iter().any(|f| f.path == source.path) {
                files.push(source);
            }
        }
        for source in files {
            for call in source
                .root
                .descendants()
                .filter(|n| n.kind() == CONSTRUCTOR_CALL)
            {
                let Some((class, keyword)) = self.constructed_by(&source, &call) else {
                    continue;
                };
                if class == owner && self.constructor_of(owner, argument_count(&call)) == Some(at) {
                    found.push((source.clone(), keyword));
                }
            }
        }
        found
    }

    /// The methods and constructors of the sources that the body of method `at` of `owner`
    /// calls, each with its calls, in the order of their first call.
    fn callees(&self, owner: &str, at: usize) -> Vec<HierarchyNode> {
        let Some(method) = self.method(owner, at) else {
            return Vec::new();
        };
        let Some(declared) = self.method_place(owner, &method) else {
            return Vec::new();
        };
        let Some(file) = self.file(&declared.path).cloned() else {
            return Vec::new();
        };
        let Some(decl) = ident_at(&file.root, declared.start)
            .and_then(|t| t.parent().ancestors().find(|n| METHODS.contains(&n.kind())))
        else {
            return Vec::new();
        };
        let mut grouped = Grouped::default();
        for node in decl.descendants() {
            let mut called: Vec<(String, usize, SyntaxToken)> = Vec::new();
            match node.kind() {
                METHOD_CALL => {
                    let Some(token) = node
                        .children()
                        .filter(|c| c.kind() == NAME)
                        .last()
                        .and_then(|name| last_ident(&name))
                    else {
                        continue;
                    };
                    let start = usize::from(token.text_range().start());
                    for target in self.declaration_in(&file, start) {
                        if let Some(Declared::Method(class, at)) = self.declared(&target) {
                            called.push((class, at, token.clone()));
                        }
                    }
                }
                NEW_EXPR => {
                    let Some(token) = node
                        .children()
                        .find(|c| c.kind() == CLASS_TYPE)
                        .and_then(|ty| last_ident(&ty))
                    else {
                        continue;
                    };
                    let start = usize::from(token.text_range().start());
                    for target in self.declaration_in(&file, start) {
                        if let Some(Declared::Class(class)) = self.declared(&target)
                            && let Some(at) = self.constructor_of(&class, argument_count(&node))
                        {
                            called.push((class, at, token.clone()));
                        }
                    }
                }
                CONSTRUCTOR_CALL => {
                    if let Some((class, keyword)) = self.constructed_by(&file, &node)
                        && let Some(at) = self.constructor_of(&class, argument_count(&node))
                    {
                        called.push((class, at, keyword));
                    }
                }
                _ => continue,
            }
            for (class, at, token) in called {
                if let (Some(callee), Some(call)) = (
                    self.method_node(&class, at),
                    place(&file, token.text_range()),
                ) {
                    grouped.add(callee, call);
                }
            }
        }
        grouped.nodes()
    }

    /// The constructor of `class` that `count` arguments call, by its place among its methods.
    fn constructor_of(&self, class: &str, count: usize) -> Option<usize> {
        self.classes.class(class)?.methods.iter().position(|m| {
            let length = m.parameters.len();
            m.modifiers.has(Modifiers::CONSTRUCTOR)
                && (length == count || (m.modifiers.has(Modifiers::VARARGS) && count + 1 >= length))
        })
    }

    /// The class whose constructor a `this(…)` or `super(…)` of `file` calls, and its keyword.
    fn constructed_by(
        &self,
        file: &SourceFile,
        call: &SyntaxNode,
    ) -> Option<(String, SyntaxToken)> {
        let keyword = call.children_with_tokens().find_map(|e| match e {
            NodeOrToken::Token(t) if matches!(t.kind(), THIS_KW | SUPER_KW) => Some(t),
            _ => None,
        })?;
        let decl = call.ancestors().find(|n| TYPES.contains(&n.kind()))?;
        let class = self.class_of(file, &decl)?;
        if keyword.kind() == THIS_KW {
            return Some((class, keyword));
        }
        match self.classes.class(&class)?.superclass.clone()? {
            TypeRef::Class(superclass) => Some((superclass.name, keyword)),
            _ => None,
        }
    }

    /// The method a declaration of `file` declares, by its class and place among its methods.
    fn method_of(&self, file: &SourceFile, decl: &SyntaxNode) -> Option<(String, usize)> {
        let name = decl.children().find(|c| c.kind() == NAME)?;
        match self.declared(&place(file, name.text_range())?)? {
            Declared::Method(class, at) => Some((class, at)),
            _ => None,
        }
    }

    /// The class a declaration of `file` declares.
    fn class_of(&self, file: &SourceFile, decl: &SyntaxNode) -> Option<String> {
        let name = decl.children().find(|c| c.kind() == NAME)?;
        match self.declared(&place(file, name.text_range())?)? {
            Declared::Class(class) => Some(class),
            _ => None,
        }
    }

    /// The innermost class `offset` of `file` is in.
    fn enclosing_class(&self, file: &SourceFile, offset: usize) -> Option<String> {
        let token = token_at(file, offset)?;
        let decl = token
            .parent()
            .ancestors()
            .find(|n| TYPES.contains(&n.kind()))?;
        self.class_of(file, &decl)
    }
}

/// The token at `offset` of `file`.
fn token_at(file: &SourceFile, offset: usize) -> Option<SyntaxToken> {
    let offset = devforge_syntax::TextSize::from(u32::try_from(offset).ok()?);
    if offset > file.root.text_range().end() {
        return None;
    }
    file.root.token_at_offset(offset).right_biased()
}

/// Nodes found under one caller or callee each, in the order they are first found.
#[derive(Default)]
struct Grouped {
    nodes: Vec<HierarchyNode>,
    index: HashMap<(String, Option<usize>), usize>,
}

impl Grouped {
    fn add(&mut self, node: HierarchyNode, call: Place) {
        let key = (node.class.clone(), node.method);
        let slot = *self.index.entry(key).or_insert_with(|| {
            self.nodes.push(node);
            self.nodes.len() - 1
        });
        self.nodes[slot].calls.push(call);
    }

    fn nodes(self) -> Vec<HierarchyNode> {
        self.nodes
    }
}

/// The `new` that makes the class whose name is `token`.
fn made_by(token: &SyntaxToken) -> Option<SyntaxNode> {
    let mut up = token
        .parent()
        .ancestors()
        .skip_while(|n| matches!(n.kind(), NAME | CLASS_TYPE));
    up.next().filter(|n| n.kind() == NEW_EXPR)
}

/// How many arguments a call passes.
fn argument_count(call: &SyntaxNode) -> usize {
    call.children()
        .find(|c| c.kind() == ARGUMENTS)
        .map_or(0, |arguments| arguments.children().count())
}

/// The last identifier of a name or a type.
fn last_ident(node: &SyntaxNode) -> Option<SyntaxToken> {
    node.descendants_with_tokens()
        .filter_map(|e| match e {
            NodeOrToken::Token(t) if t.kind() == IDENT => Some(t),
            _ => None,
        })
        .last()
}

/// The simple name of the class `binary` and what it is in: its package, or its outer class.
fn split_name(binary: &str) -> (String, String) {
    let top = top_level_of(binary);
    let package = top.rsplit_once('.').map_or("", |(p, _)| p);
    let shown = binary[package.len()..]
        .trim_start_matches('.')
        .replace('$', ".");
    match shown.rsplit_once('.') {
        Some((outer, simple)) if !package.is_empty() => {
            (format!("{package}.{outer}"), simple.to_string())
        }
        Some((outer, simple)) => (outer.to_string(), simple.to_string()),
        None => (package.to_string(), shown),
    }
}

fn parameter_types(method: &MethodStub) -> String {
    let count = method.parameters.len();
    let varargs = method.modifiers.has(Modifiers::VARARGS);
    method
        .parameters
        .iter()
        .enumerate()
        .map(
            |(index, parameter)| match (&parameter.ty, varargs && index + 1 == count) {
                (TypeRef::Array(element), true) => format!("{}...", type_text(element)),
                (ty, _) => type_text(ty),
            },
        )
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
#[path = "hierarchy_test.rs"]
mod tests;
