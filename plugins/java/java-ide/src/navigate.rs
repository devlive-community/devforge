//! Go to declaration: where what a name at an offset stands for is declared, in a project's
//! sources.
//!
//! A [`Project`] holds the parsed sources and the classes they compile against (a JDK's and
//! the libraries', which have no source here). [`Project::declaration`] reads the identifier
//! at an offset and finds:
//!
//! - in a body, a local variable, a parameter or a pattern's binding, also one a local or
//!   anonymous class captures;
//! - a field or a method of the classes around the name, declared or inherited, and those of
//!   a receiver whose type is known without inference: a local or field with a declared type,
//!   `this`, `super`, a type, a call whose method is the only one of its name and arity, `new`
//!   and casts;
//! - types where they are written (declarations, `new`, casts, imports, qualified names) and
//!   type parameters.
//!
//! What is declared outside the sources (the JDK, a jar) has no place, and neither has what
//! needs inference (a receiver typed by a lambda or a generic method), so the answer is empty
//! and the next provider is asked.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use devforge_java_hir::{AstIdMap, Body, BodySourceMap, Expr, ItemTree, Pat, TypeId};
use devforge_java_resolve::{
    BodyNames, Captures, ClassPath, ClassSet, FieldLookup, FileScope, Members, NameRef, Resolution,
    binding_name, is_body_owner, supertypes,
};
use devforge_java_stubs::{MethodStub, Modifiers, TypeRef};
use devforge_java_syntax::kinds::{
    CLASS_TYPE, FIELD_ACCESS, IDENT, IMPORT_DECL, METHOD_CALL, METHOD_DECL, NAME, NAME_EXPR,
    QUALIFIED_NAME, TYPE_PARAM, TYPE_PARAMS,
};
use devforge_syntax::{NodeOrToken, SyntaxKind, SyntaxNode, SyntaxToken, TextRange, TextSize};

/// Where a declaration's name is: a range of bytes of the file at `path`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Place {
    pub path: PathBuf,
    pub start: usize,
    pub end: usize,
}

/// A Java source file, parsed.
#[derive(Debug, Clone)]
pub struct SourceFile {
    pub path: PathBuf,
    pub text: String,
    root: SyntaxNode,
    tree: ItemTree,
    map: AstIdMap,
}

impl SourceFile {
    pub fn parse(path: PathBuf, text: String) -> Self {
        let root = devforge_java_parser::parse(&text).syntax();
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_string();
        let (tree, map) = ItemTree::lower(&root, &stem);
        Self {
            path,
            text,
            root,
            tree,
            map,
        }
    }
}

/// The sources of a project and the classes they compile against.
#[derive(Debug)]
pub struct Project {
    files: Vec<Arc<SourceFile>>,
    by_path: HashMap<PathBuf, usize>,
    classes: ClassSet,
    /// Where each class of the sources is declared: its file and item.
    declared: HashMap<String, (usize, TypeId)>,
}

impl Project {
    /// The project of `files`, whose classes are added to `classes` (those of the JDK and the
    /// libraries).
    pub fn new(mut classes: ClassSet, files: Vec<Arc<SourceFile>>) -> Self {
        let trees: Vec<ItemTree> = files.iter().map(|f| f.tree.clone()).collect();
        classes.add_sources(&trees);
        let mut declared = HashMap::new();
        for (index, file) in files.iter().enumerate() {
            let scope = FileScope::new(&file.tree, &classes);
            for (id, item) in file.tree.types() {
                if item.ast.is_some() {
                    declared.insert(scope.binary_name(id), (index, id));
                }
            }
        }
        let by_path = files
            .iter()
            .enumerate()
            .map(|(index, file)| (file.path.clone(), index))
            .collect();
        Self {
            files,
            by_path,
            classes,
            declared,
        }
    }

    pub fn file(&self, path: &Path) -> Option<&Arc<SourceFile>> {
        self.by_path.get(path).map(|&index| &self.files[index])
    }

    /// The declarations of what the name at `offset` (in bytes) of `file` stands for; `file`
    /// may be newer than the project's copy of it, or not in the project yet.
    pub fn declaration(&self, file: &SourceFile, offset: usize) -> Vec<Place> {
        if self
            .file(&file.path)
            .is_some_and(|known| known.text == file.text)
        {
            return self.declaration_in(file, offset);
        }
        self.with_file(file).declaration_in(file, offset)
    }

    /// The project with `file` in place of its copy: its classes as `file` declares them, and
    /// their places in it.
    fn with_file(&self, file: &SourceFile) -> Self {
        let mut classes = self.classes.clone();
        classes.add_sources(std::slice::from_ref(&file.tree));
        let mut files = self.files.clone();
        let index = match self.by_path.get(&file.path) {
            Some(&index) => {
                files[index] = Arc::new(file.clone());
                index
            }
            None => {
                files.push(Arc::new(file.clone()));
                files.len() - 1
            }
        };
        let mut declared = self.declared.clone();
        declared.retain(|_, (at, _)| *at != index);
        let scope = FileScope::new(&file.tree, &classes);
        for (id, item) in file.tree.types() {
            if item.ast.is_some() {
                declared.insert(scope.binary_name(id), (index, id));
            }
        }
        let mut by_path = self.by_path.clone();
        by_path.insert(file.path.clone(), index);
        Self {
            files,
            by_path,
            classes,
            declared,
        }
    }

    fn declaration_in(&self, file: &SourceFile, offset: usize) -> Vec<Place> {
        let Some(token) = ident_at(&file.root, offset) else {
            return Vec::new();
        };
        let name = token.parent();
        if name.kind() != NAME {
            return Vec::new();
        }
        let Some(context) = name.parent() else {
            return Vec::new();
        };
        let reader = Reader::new(self, file);
        match context.kind() {
            NAME_EXPR | FIELD_ACCESS | METHOD_CALL => reader.in_body(&context, token.text()),
            CLASS_TYPE => reader.class_type(&context),
            QUALIFIED_NAME
                if context
                    .parent()
                    .is_some_and(|parent| parent.kind() == IMPORT_DECL) =>
            {
                reader.imported(&context, &name)
            }
            _ => Vec::new(),
        }
    }

    /// Where the class `binary` of the sources is declared.
    fn class_place(&self, binary: &str) -> Option<Place> {
        let &(index, id) = self.declared.get(binary)?;
        let file = &self.files[index];
        let (kind, range) = file.map.get(file.tree[id].ast?)?;
        place(file, binding_name(&file.root, kind, range)?)
    }

    /// Where field `name` of the class `owner` of the sources is declared.
    fn field_place(&self, owner: &str, name: &str) -> Option<Place> {
        let &(index, id) = self.declared.get(owner)?;
        let file = &self.files[index];
        let item = &file.tree[id];
        let ast = item
            .fields
            .iter()
            .map(|&f| &file.tree[f])
            .find(|f| f.name == name)
            .and_then(|f| f.ast)
            .or_else(|| {
                item.components
                    .iter()
                    .map(|&c| &file.tree[c])
                    .find(|c| c.name == name)
                    .and_then(|c| c.ast)
            })?;
        let (kind, range) = file.map.get(ast)?;
        place(file, binding_name(&file.root, kind, range)?)
    }

    /// Where `method` of the class `owner` of the sources is declared.
    fn method_place(&self, owner: &str, method: &MethodStub) -> Option<Place> {
        let &(index, id) = self.declared.get(owner)?;
        let info = self.classes.class(owner)?;
        let at = info.methods.iter().position(|m| m == method)?;
        let file = &self.files[index];
        let item = file.tree[id].methods.get(at)?;
        let (kind, range) = file.map.get(file.tree[*item].ast?)?;
        place(file, binding_name(&file.root, kind, range)?)
    }
}

fn place(file: &SourceFile, range: TextRange) -> Option<Place> {
    Some(Place {
        path: file.path.clone(),
        start: range.start().into(),
        end: range.end().into(),
    })
}

/// The identifier at `offset`, or the one just before it.
fn ident_at(root: &SyntaxNode, offset: usize) -> Option<SyntaxToken> {
    let offset = TextSize::from(u32::try_from(offset).ok()?);
    if offset > root.text_range().end() {
        return None;
    }
    let ident = |token: Option<SyntaxToken>| token.filter(|t| t.kind() == IDENT);
    let found = root.token_at_offset(offset);
    ident(found.clone().right_biased()).or_else(|| ident(found.left_biased()))
}

/// What a receiver is, as far as it is known without inference.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Receiver {
    /// A value, or a type's static members, of the class by binary name.
    Class(String),
    /// The start of a qualified name that is no type yet.
    Package(String),
}

/// Reads one file of the project.
struct Reader<'a> {
    project: &'a Project,
    file: &'a SourceFile,
    scope: FileScope<'a, ClassSet>,
    members: Members<'a, ClassSet>,
    /// The file's types by the node that declares them.
    types: HashMap<(SyntaxKind, TextRange), TypeId>,
}

impl<'a> Reader<'a> {
    fn new(project: &'a Project, file: &'a SourceFile) -> Self {
        let types = file
            .tree
            .types()
            .filter_map(|(id, item)| Some((file.map.get(item.ast?)?, id)))
            .collect();
        Self {
            project,
            file,
            scope: FileScope::new(&file.tree, &project.classes),
            members: Members::new(&project.classes),
            types,
        }
    }

    /// The type a node is written in, if it is in one of the file's declared types.
    fn enclosing(&self, node: &SyntaxNode) -> Option<TypeId> {
        node.ancestors()
            .find_map(|n| self.types.get(&(n.kind(), n.text_range())).copied())
    }

    /// The type parameters of the methods around `node`, innermost first.
    fn method_type_params(node: &SyntaxNode) -> Vec<String> {
        node.ancestors()
            .filter(|n| n.kind() == METHOD_DECL)
            .filter_map(|method| method.children().find(|c| c.kind() == TYPE_PARAMS))
            .flat_map(|params| {
                params
                    .children()
                    .filter(|p| p.kind() == TYPE_PARAM)
                    .filter_map(|p| p.children().find(|c| c.kind() == NAME))
                    .map(|n| n.text().to_string().trim().to_string())
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// The classes around `node`, innermost first, by binary name.
    fn enclosing_classes(&self, node: &SyntaxNode) -> Vec<String> {
        let mut classes = Vec::new();
        let mut at = self.enclosing(node);
        while let Some(id) = at {
            classes.push(self.scope.binary_name(id));
            at = self.file.tree[id].outer;
        }
        classes
    }

    fn resolve_type(&self, ty: &TypeRef, node: &SyntaxNode) -> TypeRef {
        let params = Self::method_type_params(node);
        self.scope
            .resolve_type(ty, self.enclosing(node), &params)
            .ty
    }

    /// A type name as written at `node` (`List`, `Map.Entry`, `java.util.List`).
    fn resolve_name(&self, name: &str, node: &SyntaxNode) -> Resolution {
        let params = Self::method_type_params(node);
        self.scope.resolve(name, self.enclosing(node), &params)
    }

    /// Where a resolved type name is declared: a class of the sources, or a type parameter.
    fn resolution_places(&self, resolution: &Resolution, node: &SyntaxNode) -> Vec<Place> {
        match resolution {
            Resolution::Class(binary) => self.project.class_place(binary).into_iter().collect(),
            Resolution::Ambiguous(binaries) => binaries
                .iter()
                .filter_map(|b| self.project.class_place(b))
                .collect(),
            Resolution::TypeVariable(name) => self.type_parameter(node, name).into_iter().collect(),
            Resolution::NotFound => Vec::new(),
        }
    }

    /// The type parameter `name` in scope at `node`.
    fn type_parameter(&self, node: &SyntaxNode, name: &str) -> Option<Place> {
        let ident = node.ancestors().find_map(|ancestor| {
            ancestor
                .children()
                .filter(|c| c.kind() == TYPE_PARAMS)
                .flat_map(|params| params.children().filter(|p| p.kind() == TYPE_PARAM))
                .filter_map(|p| p.children().find(|c| c.kind() == NAME))
                .find(|n| n.text().to_string().trim() == name)
        })?;
        let token = first_token(&ident)?;
        place(self.file, token.text_range())
    }

    /// A type written at a class type node, up to the name asked for.
    fn class_type(&self, node: &SyntaxNode) -> Vec<Place> {
        let name = qualified_type_name(node);
        let resolution = self.resolve_name(&name, node);
        self.resolution_places(&resolution, node)
    }

    /// A name of an import, up to `name`: a class, or a static member's class.
    fn imported(&self, qualified: &SyntaxNode, name: &SyntaxNode) -> Vec<Place> {
        let prefix: Vec<String> = qualified
            .children()
            .filter(|c| c.kind() == NAME)
            .take_while(|c| c.text_range().start() <= name.text_range().start())
            .map(|c| c.text().to_string().trim().to_string())
            .collect();
        let dotted = prefix.join(".");
        if let Some(binary) = self.scope.canonical(&dotted)
            && let Some(found) = self.project.class_place(&binary)
        {
            return vec![found];
        }
        // A static member: the class is the prefix before it.
        let Some((class, member)) = dotted.rsplit_once('.') else {
            return Vec::new();
        };
        let Some(binary) = self.scope.canonical(class) else {
            return Vec::new();
        };
        let mut found: Vec<Place> = self.field(&binary, member).into_iter().collect();
        found.extend(self.methods(&binary, member, None));
        found
    }

    /// A name in an expression: a variable, a field, a method or a type.
    fn in_body(&self, context: &SyntaxNode, name: &str) -> Vec<Place> {
        let Some(owner) = context.ancestors().find(is_body_owner) else {
            return Vec::new();
        };
        let (body, map) = Body::lower(&owner);
        let Some(expr) = map.expr_of(context) else {
            return Vec::new();
        };
        let names = BodyNames::resolve(&body);
        let walk = Walk {
            reader: self,
            owner: &owner,
            body: &body,
            map: &map,
            names: &names,
        };
        match &body[expr] {
            Expr::Name(_) => walk.simple_name(expr, name, context),
            Expr::Field { receiver, .. } => match walk.receiver(*receiver) {
                Some(Receiver::Class(class)) => {
                    let field = self.field(&class, name);
                    if field.is_some() {
                        return field.into_iter().collect();
                    }
                    self.members
                        .member_type(&class, name)
                        .and_then(|member| self.project.class_place(&member))
                        .into_iter()
                        .collect()
                }
                Some(Receiver::Package(package)) => self.resolution_places(
                    &self.resolve_name(&format!("{package}.{name}"), context),
                    context,
                ),
                None => Vec::new(),
            },
            Expr::Call { receiver, args, .. } => {
                let classes = match receiver {
                    Some(receiver) => match walk.receiver(*receiver) {
                        Some(Receiver::Class(class)) => vec![class],
                        _ => return Vec::new(),
                    },
                    None => self.enclosing_classes(context),
                };
                classes
                    .iter()
                    .map(|class| self.methods(class, name, Some(args.len())))
                    .find(|found| !found.is_empty())
                    .unwrap_or_default()
            }
            _ => Vec::new(),
        }
    }

    /// Field `name` of `class`, declared or inherited.
    fn field(&self, class: &str, name: &str) -> Option<Place> {
        match self.members.field(class, name) {
            FieldLookup::Found(owner, _) => self.project.field_place(&owner, name),
            FieldLookup::Ambiguous(_) | FieldLookup::NotFound => None,
        }
    }

    /// The methods `name` of `class` that take `arity` arguments (any count when `None`).
    fn methods(&self, class: &str, name: &str, arity: Option<usize>) -> Vec<Place> {
        self.members
            .methods(class, name)
            .iter()
            .filter(|(_, method)| arity.is_none_or(|n| takes(method, n)))
            .filter_map(|(owner, method)| self.project.method_place(owner, method))
            .collect()
    }

    /// The field `name` of the classes around `node`, innermost first, with its class.
    fn enclosing_field(&self, node: &SyntaxNode, name: &str) -> Option<(String, TypeRef)> {
        self.enclosing_classes(node).into_iter().find_map(|class| {
            match self.members.field(&class, name) {
                FieldLookup::Found(owner, field) => Some((owner, field.ty)),
                _ => None,
            }
        })
    }
}

/// Whether `method` takes `count` arguments.
fn takes(method: &MethodStub, count: usize) -> bool {
    let fixed = method.parameters.len();
    if method.modifiers.has(Modifiers::VARARGS) {
        count + 1 >= fixed
    } else {
        count == fixed
    }
}

/// One body of the file, lowered.
struct Walk<'a, 'r> {
    reader: &'r Reader<'a>,
    owner: &'r SyntaxNode,
    body: &'r Body,
    map: &'r BodySourceMap,
    names: &'r BodyNames,
}

impl Walk<'_, '_> {
    /// A simple name: a local, a captured local, a field of a class around it, or a type.
    fn simple_name(
        &self,
        expr: devforge_java_hir::ExprId,
        name: &str,
        at: &SyntaxNode,
    ) -> Vec<Place> {
        let reader = self.reader;
        let root = &reader.file.root;
        match self.names.name(expr) {
            Some(NameRef::Local(pat)) => self
                .map
                .pat_syntax(pat)
                .and_then(|(kind, range)| binding_name(root, kind, range))
                .and_then(|range| place(reader.file, range))
                .into_iter()
                .collect(),
            Some(NameRef::Outside) | None => {
                let inherits = |class: &SyntaxNode, name: &str| self.inherits(class, name);
                if let Some(range) = Captures::new().declaration(root, self.owner, name, &inherits)
                {
                    return place(reader.file, range).into_iter().collect();
                }
                if let Some((owner, _)) = reader.enclosing_field(at, name) {
                    return reader
                        .project
                        .field_place(&owner, name)
                        .into_iter()
                        .collect();
                }
                reader.resolution_places(&reader.resolve_name(name, at), at)
            }
        }
    }

    /// Whether a supertype the local or anonymous class `class` names gives it field `name`.
    fn inherits(&self, class: &SyntaxNode, name: &str) -> bool {
        let reader = self.reader;
        supertypes(class).iter().any(|ty| {
            let TypeRef::Class(resolved) = reader.resolve_type(ty, class) else {
                return false;
            };
            match reader.members.field(&resolved.name, name) {
                FieldLookup::Found(_, field) => !field.modifiers.has(Modifiers::PRIVATE),
                FieldLookup::Ambiguous(_) => true,
                FieldLookup::NotFound => false,
            }
        })
    }

    /// What the expression `expr` is, as a receiver.
    fn receiver(&self, expr: devforge_java_hir::ExprId) -> Option<Receiver> {
        let reader = self.reader;
        let node = self.node(expr)?;
        let class_of = |ty: &TypeRef| match ty {
            TypeRef::Class(class) => Some(Receiver::Class(class.name.clone())),
            _ => None,
        };
        match &self.body[expr] {
            Expr::Name(name) => match self.names.name(expr) {
                Some(NameRef::Local(pat)) => match &self.body[pat] {
                    Pat::Bind { ty: Some(ty), .. } => class_of(&reader.resolve_type(ty, &node)),
                    _ => None,
                },
                _ => {
                    if let Some((_, ty)) = reader.enclosing_field(&node, name) {
                        return class_of(&ty);
                    }
                    match reader.resolve_name(name, &node) {
                        Resolution::Class(binary) => Some(Receiver::Class(binary)),
                        Resolution::NotFound => Some(Receiver::Package(name.clone())),
                        _ => None,
                    }
                }
            },
            Expr::This { qualifier: None } => reader
                .enclosing_classes(&node)
                .into_iter()
                .next()
                .map(Receiver::Class),
            Expr::Super { qualifier: None } => {
                let class = reader.enclosing_classes(&node).into_iter().next()?;
                let info = reader.project.classes.class(&class)?;
                info.superclass.as_ref().and_then(class_of)
            }
            Expr::Field { receiver, name } => match self.receiver(*receiver)? {
                Receiver::Class(class) => match reader.members.field(&class, name) {
                    FieldLookup::Found(_, field) => class_of(&field.ty),
                    _ => reader
                        .members
                        .member_type(&class, name)
                        .map(Receiver::Class),
                },
                Receiver::Package(package) => {
                    let dotted = format!("{package}.{name}");
                    match reader.resolve_name(&dotted, &node) {
                        Resolution::Class(binary) => Some(Receiver::Class(binary)),
                        _ => Some(Receiver::Package(dotted)),
                    }
                }
            },
            Expr::Call {
                receiver,
                name,
                args,
                ..
            } => {
                let classes = match receiver {
                    Some(receiver) => match self.receiver(*receiver)? {
                        Receiver::Class(class) => vec![class],
                        Receiver::Package(_) => return None,
                    },
                    None => reader.enclosing_classes(&node),
                };
                let methods = classes
                    .iter()
                    .map(|class| reader.members.methods(class, name))
                    .find(|found| !found.is_empty())?;
                let mut matching = methods.iter().filter(|(_, m)| takes(m, args.len()));
                let (_, method) = matching.next()?;
                if matching.next().is_some() || !method.type_parameters.is_empty() {
                    return None;
                }
                class_of(&method.return_type)
            }
            Expr::New { ty, .. } => class_of(&reader.resolve_type(ty, &node)),
            Expr::Cast { types, .. } => class_of(&reader.resolve_type(types.first()?, &node)),
            _ => None,
        }
    }

    fn node(&self, expr: devforge_java_hir::ExprId) -> Option<SyntaxNode> {
        let (kind, range) = self.map.expr_syntax(expr)?;
        devforge_java_resolve::node_at(&self.reader.file.root, kind, range)
    }
}

/// The name a class type node writes up to its own name, without type arguments or
/// annotations: `Map.Entry` for the `Entry` of `Map<K, V>.Entry`.
fn qualified_type_name(node: &SyntaxNode) -> String {
    let mut segments = Vec::new();
    let mut at = Some(node.clone());
    while let Some(ty) = at {
        if let Some(name) = ty.children().find(|c| c.kind() == NAME) {
            segments.push(name.text().to_string().trim().to_string());
        }
        at = ty.children().find(|c| c.kind() == CLASS_TYPE);
    }
    segments.reverse();
    segments.join(".")
}

fn first_token(node: &SyntaxNode) -> Option<SyntaxToken> {
    node.descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .find(|token| token.kind() == IDENT)
}

#[cfg(test)]
#[path = "navigate_test.rs"]
mod tests;
