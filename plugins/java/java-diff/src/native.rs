//! DevForge's answers: the same facts javac's are, from the item trees, the name scopes and
//! the bodies' local names.

use std::collections::HashMap;

use devforge_java_hir::{AstIdMap, Body, BodySourceMap, Expr, ItemTree, MethodId, Pat, TypeId};
use devforge_java_resolve::{
    BodyNames, ClassAt, ClassPath, ClassSet, FieldLookup, FileScope, Members, NameRef,
};
use devforge_java_stubs::{Modifiers, TypeKind, TypeParameter, TypeRef, type_ref};
use devforge_java_syntax::kinds::{
    ANNOTATION_TYPE_DECL, CLASS_BODY, CLASS_DECL, COMPACT_CONSTRUCTOR_DECL, CONSTRUCTOR_DECL,
    ENUM_BODY, ENUM_CONSTANT, ENUM_DECL, EXTENDS_CLAUSE, FIELD_DECL, IDENT, IMPLEMENTS_CLAUSE,
    INITIALIZER_BLOCK, INTERFACE_DECL, METHOD_DECL, NAME, NEW_EXPR, RECORD_DECL, RECORD_HEADER,
    SOURCE_FILE, VARIABLE_DECLARATOR,
};
use devforge_java_syntax::nodes;
use devforge_syntax::{AstNode, SyntaxKind, SyntaxNode, TextRange};

use crate::fact::{DECL, Fact, LTYPE, NAME as NAME_FACT, render};

/// A Java source file.
#[derive(Debug, Clone)]
pub struct Source {
    /// Its path, as javac is given it.
    pub path: String,
    pub text: String,
}

struct Parsed<'a> {
    source: &'a Source,
    root: SyntaxNode,
    tree: ItemTree,
    map: AstIdMap,
}

/// DevForge's facts of `sources`, whose classes are added to `classes` (which holds those of
/// the JDK and the libraries).
pub fn native_facts(sources: &[Source], classes: &mut ClassSet) -> Vec<Fact> {
    let parsed: Vec<Parsed> = sources
        .iter()
        .map(|source| {
            let root = devforge_java_parser::parse(&source.text).syntax();
            let (tree, map) = ItemTree::lower(&root, file_stem(&source.path));
            Parsed {
                source,
                root,
                tree,
                map,
            }
        })
        .collect();
    let trees: Vec<ItemTree> = parsed.iter().map(|p| p.tree.clone()).collect();
    classes.add_sources(&trees);
    let classes: &ClassSet = classes;
    let mut facts = Vec::new();
    for file in &parsed {
        let scope = FileScope::new(&file.tree, classes);
        declarations(file, &scope, &mut facts);
        bodies(file, &scope, classes, &mut facts);
    }
    facts
}

fn file_stem(path: &str) -> &str {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    name.strip_suffix(".java").unwrap_or(name)
}

fn declarations<C: ClassPath + ?Sized>(file: &Parsed, scope: &FileScope<C>, facts: &mut Vec<Fact>) {
    let tree = &file.tree;
    let path = file.source.path.as_str();
    let mut fact = |key: String, ty: &TypeRef| {
        facts.push(Fact::new(path, DECL, key, render(ty)));
    };
    for (id, item) in tree.types() {
        if item.ast.is_none() {
            continue;
        }
        let binary = scope.binary_name(id);
        let header = |ty: &TypeRef| scope.resolve_header_type(ty, id).ty;
        let (extends, implements) = match item.kind {
            TypeKind::Class => ("extends", "implements"),
            TypeKind::Interface => ("extends", ""),
            TypeKind::Enum | TypeKind::Record => ("", "implements"),
            TypeKind::Annotation => ("", ""),
        };
        if !extends.is_empty() {
            for (index, ty) in item.extends.iter().enumerate() {
                fact(format!("{binary}#{extends}.{index}"), &header(ty));
            }
        }
        if !implements.is_empty() {
            for (index, ty) in item.implements.iter().enumerate() {
                fact(format!("{binary}#{implements}.{index}"), &header(ty));
            }
        }
        for parameter in &item.type_parameters {
            for (index, bound) in parameter.bounds.iter().enumerate() {
                let key = format!("{binary}#{}.bound.{index}", parameter.name);
                fact(key, &header(bound));
            }
        }
        let member =
            |ty: &TypeRef, type_params: &[String]| scope.resolve_type(ty, Some(id), type_params).ty;
        for &component in &item.components {
            let component = &tree[component];
            fact(
                format!("{binary}#{}", component.name),
                &member(&component.ty, &[]),
            );
        }
        for &field in &item.fields {
            let field = &tree[field];
            fact(format!("{binary}#{}", field.name), &member(&field.ty, &[]));
        }
        let mut ordinals: HashMap<&str, usize> = HashMap::new();
        for &method in &item.methods {
            let method = &tree[method];
            let constructor = method.modifiers.has(Modifiers::CONSTRUCTOR);
            let name = if constructor {
                "<init>"
            } else {
                method.name.as_str()
            };
            let ordinal = ordinals.entry(name).or_default();
            let key = format!("{binary}#{name}@{ordinal}");
            *ordinal += 1;
            let type_params = names(&method.type_parameters);
            if !constructor {
                fact(
                    format!("{key}.return"),
                    &member(&method.return_type, &type_params),
                );
            }
            for (index, parameter) in method.parameters.iter().enumerate() {
                fact(
                    format!("{key}.param.{index}"),
                    &member(&parameter.ty, &type_params),
                );
            }
            for (index, thrown) in method.throws.iter().enumerate() {
                fact(
                    format!("{key}.throws.{index}"),
                    &member(thrown, &type_params),
                );
            }
            for parameter in &method.type_parameters {
                for (index, bound) in parameter.bounds.iter().enumerate() {
                    fact(
                        format!("{key}.{}.bound.{index}", parameter.name),
                        &member(bound, &type_params),
                    );
                }
            }
        }
    }
}

fn names(parameters: &[TypeParameter]) -> Vec<String> {
    parameters.iter().map(|p| p.name.clone()).collect()
}

/// The facts of every body of the file: the local names its expressions use, and the types
/// its variables declare.
fn bodies<C: ClassPath + ?Sized>(
    file: &Parsed,
    scope: &FileScope<C>,
    classes: &C,
    facts: &mut Vec<Fact>,
) {
    let tree = &file.tree;
    let path = file.source.path.as_str();
    let types: HashMap<(SyntaxKind, TextRange), TypeId> = tree
        .types()
        .filter_map(|(id, item)| Some((file.map.get(item.ast?)?, id)))
        .collect();
    let methods: HashMap<(SyntaxKind, TextRange), MethodId> = tree
        .types()
        .flat_map(|(_, item)| item.methods.iter().copied())
        .filter_map(|id| Some((file.map.get(tree[id].ast?)?, id)))
        .collect();
    // The type and the method type parameters a node is written in.
    let context = |node: &SyntaxNode| {
        let enclosing = node
            .ancestors()
            .find_map(|n| types.get(&(n.kind(), n.text_range())).copied());
        let type_params = node
            .ancestors()
            .find_map(|n| methods.get(&(n.kind(), n.text_range())).copied())
            .map(|method| names(&tree[method].type_parameters))
            .unwrap_or_default();
        (enclosing, type_params)
    };
    let members = Members::new(classes);
    // Whether a supertype that the class `class` names gives it a field `name`.
    let inherits = |class: &SyntaxNode, name: &str| {
        let (enclosing, type_params) = context(class);
        supertypes(class).iter().any(|ty| {
            let TypeRef::Class(resolved) = scope.resolve_type(ty, enclosing, &type_params).ty
            else {
                return false;
            };
            match members.field(&resolved.name, name) {
                FieldLookup::Found(_, field) => !field.modifiers.has(Modifiers::PRIVATE),
                FieldLookup::Ambiguous(_) => true,
                FieldLookup::NotFound => false,
            }
        })
    };
    let mut outer_bodies = HashMap::new();
    for node in file.root.descendants().filter(is_body_owner) {
        let (enclosing, type_params) = context(&node);
        let (body, map) = Body::lower(&node);
        let local = BodyNames::resolve(&body);
        for (id, expr) in body.exprs() {
            let Expr::Name(name) = expr else {
                continue;
            };
            let declared = match local.name(id) {
                Some(NameRef::Local(pat)) => map
                    .pat_syntax(pat)
                    .and_then(|(kind, range)| binding_name(&file.root, kind, range)),
                Some(NameRef::Outside) => {
                    captured(&file.root, &node, name, &inherits, &mut outer_bodies)
                }
                None => None,
            };
            let used = map
                .expr_syntax(id)
                .and_then(|(kind, range)| first_ident(&file.root, kind, range));
            if let (Some(used), Some(declared)) = (used, declared) {
                facts.push(Fact::new(
                    path,
                    NAME_FACT,
                    used.to_string(),
                    declared.to_string(),
                ));
            }
        }
        for (id, pat) in body.pats() {
            let Pat::Bind {
                name: Some(_),
                ty: Some(ty),
                ..
            } = pat
            else {
                continue;
            };
            if body.params.contains(&id) || local.pat_classes.contains_key(&id) {
                continue;
            }
            let Some(at) = map
                .pat_syntax(id)
                .and_then(|(kind, range)| binding_name(&file.root, kind, range))
            else {
                continue;
            };
            let resolved = scope.resolve_type(ty, enclosing, &type_params).ty;
            facts.push(Fact::new(path, LTYPE, at.to_string(), render(&resolved)));
        }
    }
}

/// A body lowered, with its names.
struct Lowered {
    map: BodySourceMap,
    names: BodyNames,
}

/// Where the variable that `name`, used in the body of `owner` and declared in none of its
/// scopes, is declared when it is captured: a local variable of a body around a local or
/// anonymous class that `owner` is in, which no field of a class in between hides: one it
/// declares, or one it inherits (`inherits`).
fn captured(
    root: &SyntaxNode,
    owner: &SyntaxNode,
    name: &str,
    inherits: &dyn Fn(&SyntaxNode, &str) -> bool,
    lowered: &mut HashMap<(SyntaxKind, TextRange), Lowered>,
) -> Option<usize> {
    let mut at = owner.parent();
    while let Some(node) = at {
        let class = class_body(&node);
        if class
            .as_ref()
            .is_some_and(|members| declares_field(&node, members, name) || inherits(&node, name))
        {
            return None;
        }
        let local = class.is_some()
            && (node.kind() == NEW_EXPR
                || node
                    .parent()
                    .is_some_and(|p| !matches!(p.kind(), CLASS_BODY | ENUM_BODY | SOURCE_FILE)));
        if !local {
            at = node.parent();
            continue;
        }
        if matches!(
            node.kind(),
            RECORD_DECL | ENUM_DECL | INTERFACE_DECL | ANNOTATION_TYPE_DECL
        ) {
            // Static: they capture nothing.
            return None;
        }
        let outer = node.ancestors().skip(1).find(is_body_owner)?;
        let entry = lowered
            .entry((outer.kind(), outer.text_range()))
            .or_insert_with(|| {
                let (body, map) = Body::lower(&outer);
                Lowered {
                    names: BodyNames::resolve(&body),
                    map,
                }
            });
        let class_at = if node.kind() == NEW_EXPR {
            entry.map.expr_of(&node).map(ClassAt::Anonymous)
        } else {
            entry.map.stmt_of(&node).map(ClassAt::Local)
        };
        if let Some(pat) = class_at.and_then(|at| entry.names.class_scope(at, name)) {
            let (kind, range) = entry.map.pat_syntax(pat)?;
            return binding_name(root, kind, range);
        }
        at = outer.parent();
    }
    None
}

/// The member list of a class declaration or an anonymous class's `new`, if `node` is one.
fn class_body(node: &SyntaxNode) -> Option<SyntaxNode> {
    if !matches!(
        node.kind(),
        CLASS_DECL | INTERFACE_DECL | ENUM_DECL | RECORD_DECL | ANNOTATION_TYPE_DECL | NEW_EXPR
    ) {
        return None;
    }
    node.children()
        .find(|child| matches!(child.kind(), CLASS_BODY | ENUM_BODY))
}

/// The supertypes a class declaration or an anonymous class's `new` names, as written.
fn supertypes(class: &SyntaxNode) -> Vec<TypeRef> {
    let direct = |node: &SyntaxNode| {
        node.children()
            .filter_map(nodes::Type::cast)
            .map(|ty| type_ref(Some(ty)))
            .collect::<Vec<_>>()
    };
    if class.kind() == NEW_EXPR {
        return direct(class);
    }
    class
        .children()
        .filter(|child| matches!(child.kind(), EXTENDS_CLAUSE | IMPLEMENTS_CLAUSE))
        .flat_map(|clause| direct(&clause))
        .collect()
}

/// Whether the class `class` with the members `body` declares a field `name`: one of its
/// fields, enum constants or record components.
fn declares_field(class: &SyntaxNode, body: &SyntaxNode, name: &str) -> bool {
    let named = |node: &SyntaxNode| {
        node.children()
            .find(|child| child.kind() == NAME)
            .is_some_and(|n| n.text().trim() == name)
    };
    let fields = body
        .children()
        .filter(|member| member.kind() == FIELD_DECL)
        .flat_map(|field| field.children())
        .filter(|node| node.kind() == VARIABLE_DECLARATOR);
    let constants = body
        .children()
        .filter(|member| member.kind() == ENUM_CONSTANT);
    let components = class
        .children()
        .filter(|child| child.kind() == RECORD_HEADER)
        .flat_map(|header| header.children());
    fields
        .chain(constants)
        .chain(components)
        .any(|node| named(&node))
}

/// Whether `node` has a body of its own: a method, constructor, initializer, field
/// initializer or enum constant.
fn is_body_owner(node: &SyntaxNode) -> bool {
    match node.kind() {
        METHOD_DECL
        | CONSTRUCTOR_DECL
        | COMPACT_CONSTRUCTOR_DECL
        | INITIALIZER_BLOCK
        | ENUM_CONSTANT => true,
        VARIABLE_DECLARATOR => node.parent().is_some_and(|p| p.kind() == FIELD_DECL),
        _ => false,
    }
}

/// The node of `kind` that spans `range`.
fn node_at(root: &SyntaxNode, kind: SyntaxKind, range: TextRange) -> Option<SyntaxNode> {
    let covering = root.covering_element(range);
    let start = match covering {
        devforge_syntax::NodeOrToken::Node(node) => node,
        devforge_syntax::NodeOrToken::Token(token) => token.parent(),
    };
    start
        .ancestors()
        .find(|n| n.kind() == kind && n.text_range() == range)
}

/// Where the first identifier of the node of `kind` at `range` starts.
fn first_ident(root: &SyntaxNode, kind: SyntaxKind, range: TextRange) -> Option<usize> {
    node_at(root, kind, range)?
        .descendants_with_tokens()
        .filter_map(devforge_syntax::NodeOrToken::into_token)
        .find(|token| token.kind() == IDENT)
        .map(|token| usize::from(token.text_range().start()))
}

/// Where the name a binding declares starts: its own name node, or the one under it.
fn binding_name(root: &SyntaxNode, kind: SyntaxKind, range: TextRange) -> Option<usize> {
    let node = node_at(root, kind, range)?;
    let name = if node.kind() == NAME {
        node
    } else {
        node.children().find(|child| child.kind() == NAME)?
    };
    first_ident(root, NAME, name.text_range())
}

#[cfg(test)]
#[path = "native_test.rs"]
mod tests;
