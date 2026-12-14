//! DevForge's answers: the same facts javac's are, from the item trees, the name scopes and
//! the bodies' local names.

use std::collections::HashMap;

use devforge_java_hir::{AstIdMap, Body, Expr, ItemTree, MethodId, Pat, TypeId};
use devforge_java_resolve::{BodyNames, ClassPath, ClassSet, FileScope, NameRef};
use devforge_java_stubs::{Modifiers, TypeKind, TypeParameter, TypeRef};
use devforge_java_syntax::kinds::{
    COMPACT_CONSTRUCTOR_DECL, CONSTRUCTOR_DECL, ENUM_CONSTANT, FIELD_DECL, IDENT,
    INITIALIZER_BLOCK, METHOD_DECL, NAME, VARIABLE_DECLARATOR,
};
use devforge_syntax::{SyntaxKind, SyntaxNode, TextRange};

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
        bodies(file, &scope, &mut facts);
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
fn bodies<C: ClassPath + ?Sized>(file: &Parsed, scope: &FileScope<C>, facts: &mut Vec<Fact>) {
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
    for node in file.root.descendants().filter(is_body_owner) {
        let enclosing = node
            .ancestors()
            .find_map(|n| types.get(&(n.kind(), n.text_range())).copied());
        let type_params = node
            .ancestors()
            .find_map(|n| methods.get(&(n.kind(), n.text_range())).copied())
            .map(|method| names(&tree[method].type_parameters))
            .unwrap_or_default();
        let (body, map) = Body::lower(&node);
        let local = BodyNames::resolve(&body);
        for (id, expr) in body.exprs() {
            let (Expr::Name(_), Some(NameRef::Local(pat))) = (expr, local.name(id)) else {
                continue;
            };
            let used = map
                .expr_syntax(id)
                .and_then(|(kind, range)| first_ident(&file.root, kind, range));
            let declared = map
                .pat_syntax(pat)
                .and_then(|(kind, range)| binding_name(&file.root, kind, range));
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
