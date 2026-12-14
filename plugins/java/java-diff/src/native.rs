//! DevForge's answers: the same facts javac's are, from the item trees, the name scopes and
//! the bodies' local names.

use std::collections::HashMap;

use devforge_java_hir::{AstIdMap, Body, Expr, ItemTree, MethodId, Pat, TypeId};
use devforge_java_resolve::{
    BodyNames, Captures, ClassPath, ClassSet, FieldLookup, FileScope, Members, NameRef,
    binding_name, first_ident, is_body_owner, supertypes,
};
use devforge_java_stubs::{Modifiers, TypeKind, TypeParameter, TypeRef};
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
    let mut captures = Captures::new();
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
                Some(NameRef::Outside) => captures.declaration(&file.root, &node, name, &inherits),
                None => None,
            };
            let used = map
                .expr_syntax(id)
                .and_then(|(kind, range)| first_ident(&file.root, kind, range));
            if let (Some(used), Some(declared)) = (used, declared) {
                facts.push(Fact::new(
                    path,
                    NAME_FACT,
                    usize::from(used.start()).to_string(),
                    usize::from(declared.start()).to_string(),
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
            facts.push(Fact::new(
                path,
                LTYPE,
                usize::from(at.start()).to_string(),
                render(&resolved),
            ));
        }
    }
}

#[cfg(test)]
#[path = "native_test.rs"]
mod tests;
