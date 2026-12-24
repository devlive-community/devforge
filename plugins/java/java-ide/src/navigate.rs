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
//!
//! From the declaration (or from a declaration's own name), [`Project::implementations`] finds
//! the classes of the sources that extend or implement a type and the methods that override a
//! method, and [`Project::type_declaration`] the declaration of the type of a variable, a
//! field or what a method returns.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use devforge_java_hir::{AstIdMap, Body, BodySourceMap, Expr, ItemTree, Pat, TypeId};
use devforge_java_resolve::{
    BodyNames, Captures, ClassPath, ClassSet, FieldLookup, FileScope, Members, NameRef, Resolution,
    binding_name, is_body_owner, supertypes,
};
use devforge_java_stubs::{MethodStub, Modifiers, TypeRef};
use devforge_java_syntax::kinds::{
    CLASS_TYPE, CONSTRUCTOR_DECL, FIELD_ACCESS, IDENT, IMPORT_DECL, METHOD_CALL, METHOD_DECL, NAME,
    NAME_EXPR, QUALIFIED_NAME, TYPE_PARAM, TYPE_PARAMS,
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
    /// Where the parser found the text wrong.
    errors: Vec<devforge_syntax::TextSize>,
}

impl SourceFile {
    pub fn parse(path: PathBuf, text: String) -> Self {
        let parse = devforge_java_parser::parse(&text);
        let root = parse.syntax();
        let errors = parse.errors.iter().map(|error| error.offset).collect();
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
            errors,
        }
    }

    pub(crate) fn root(&self) -> &SyntaxNode {
        &self.root
    }

    #[cfg(test)]
    pub(crate) fn tree(&self) -> &ItemTree {
        &self.tree
    }

    pub(crate) fn map(&self) -> &AstIdMap {
        &self.map
    }

    /// The name of its file without the extension: the class its top-level members make.
    pub(crate) fn stem(&self) -> String {
        self.path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_string()
    }

    /// This file with `tree` for its items.
    pub(crate) fn with_tree(&self, tree: ItemTree) -> SourceFile {
        SourceFile {
            tree,
            ..self.clone()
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

    /// The source files, in no particular order.
    pub fn sources(&self) -> &[Arc<SourceFile>] {
        &self.files
    }

    pub fn file(&self, path: &Path) -> Option<&Arc<SourceFile>> {
        self.by_path.get(path).map(|&index| &self.files[index])
    }

    /// The declarations of what the name at `offset` (in bytes) of `file` stands for; `file`
    /// may be newer than the project's copy of it, or not in the project yet.
    pub fn declaration(&self, file: &SourceFile, offset: usize) -> Vec<Place> {
        self.as_of(file, |project| project.declaration_in(file, offset))
    }

    /// What implements or overrides what the name at `offset` of `file` stands for: the
    /// classes of the sources that extend or implement a type, the methods that override a
    /// method.
    pub fn implementations(&self, file: &SourceFile, offset: usize) -> Vec<Place> {
        self.as_of(file, |project| {
            let mut found = Vec::new();
            for symbol in project.symbols(file, offset) {
                match symbol {
                    Declared::Class(class) => found.extend(
                        project
                            .subtypes(&class)
                            .iter()
                            .filter_map(|sub| project.class_place(sub)),
                    ),
                    Declared::Method(owner, at) => found.extend(project.overriding(&owner, at)),
                    Declared::Typed(..) | Declared::TypeParameter => {}
                }
            }
            unique(found)
        })
    }

    /// The declaration of the type of what the name at `offset` of `file` stands for: a
    /// variable's or a field's type, what a method returns, a type itself.
    pub fn type_declaration(&self, file: &SourceFile, offset: usize) -> Vec<Place> {
        self.as_of(file, |project| {
            let mut found = Vec::new();
            for symbol in project.symbols(file, offset) {
                match symbol {
                    Declared::Class(class) => found.extend(project.class_place(&class)),
                    Declared::Method(owner, at) => {
                        let Some(method) = project.method(&owner, at) else {
                            continue;
                        };
                        found.extend(project.type_places(&method.return_type, None));
                    }
                    Declared::Typed(ty, node) => {
                        let file = project.file(&node.0).cloned();
                        let at = file.as_deref().map(|file| (file, &node.1));
                        found.extend(project.type_places(&ty, at));
                    }
                    Declared::TypeParameter => {}
                }
            }
            unique(found)
        })
    }

    /// What `ask` answers of the project as of `file`, which may be newer than the project's
    /// copy of it or not in the project yet.
    fn as_of<T>(&self, file: &SourceFile, ask: impl FnOnce(&Self) -> T) -> T {
        if self
            .file(&file.path)
            .is_some_and(|known| known.text == file.text)
        {
            return ask(self);
        }
        ask(&self.with_file(file))
    }

    /// What the identifier at `offset` declares, or else what it stands for.
    fn symbols(&self, file: &SourceFile, offset: usize) -> Vec<Declared> {
        let Some(token) = ident_at(&file.root, offset) else {
            return Vec::new();
        };
        if let Some(own) = place(file, token.text_range())
            && let Some(declared) = self.declared(&own)
        {
            return vec![declared];
        }
        self.declaration_in(file, offset)
            .iter()
            .filter_map(|found| self.declared(found))
            .collect()
    }

    /// What is declared with its name at `at`.
    fn declared(&self, at: &Place) -> Option<Declared> {
        let file = self.file(&at.path)?;
        let range = TextRange::new(
            TextSize::from(u32::try_from(at.start).ok()?),
            TextSize::from(u32::try_from(at.end).ok()?),
        );
        let named = |ast: Option<_>| {
            ast.and_then(|ast| file.map.get(ast))
                .and_then(|(kind, node)| binding_name(&file.root, kind, node))
                == Some(range)
        };
        let scope = FileScope::new(&file.tree, &self.classes);
        for (id, item) in file.tree.types() {
            if named(item.ast) {
                return Some(Declared::Class(scope.binary_name(id)));
            }
            if let Some(at) = item.methods.iter().position(|&m| named(file.tree[m].ast)) {
                return Some(Declared::Method(scope.binary_name(id), at));
            }
            let field = item
                .fields
                .iter()
                .map(|&f| (&file.tree[f].name, file.tree[f].ast))
                .chain(
                    item.components
                        .iter()
                        .map(|&c| (&file.tree[c].name, file.tree[c].ast)),
                )
                .find(|(_, ast)| named(*ast));
            if let Some((name, _)) = field {
                let FieldLookup::Found(_, field) =
                    Members::new(&self.classes).field(&scope.binary_name(id), name)
                else {
                    return None;
                };
                let node = file.root.covering_element(range).parent()?;
                return Some(Declared::Typed(field.ty, (at.path.clone(), node)));
            }
        }
        let token = file.root.covering_element(range).into_token()?;
        let name = token.parent();
        if name.parent().is_some_and(|p| p.kind() == TYPE_PARAM) {
            return Some(Declared::TypeParameter);
        }
        // A variable: a parameter, a local or a pattern's binding.
        let owner = name.ancestors().find(is_body_owner)?;
        let (body, map) = Body::lower(&owner);
        body.pats().find_map(|(pat, declared)| {
            let (kind, node) = map.pat_syntax(pat)?;
            if binding_name(&file.root, kind, node)? != range {
                return None;
            }
            let Pat::Bind { ty: Some(ty), .. } = declared else {
                return None;
            };
            let ty = Reader::new(self, file).resolve_type(ty, &name);
            Some(Declared::Typed(ty, (at.path.clone(), name.clone())))
        })
    }

    /// Method `at` of the class `owner`, as its class declares it.
    fn method(&self, owner: &str, at: usize) -> Option<MethodStub> {
        self.classes.class(owner)?.methods.get(at).cloned()
    }

    /// The classes of the sources that extend or implement `class`, near or far.
    fn subtypes(&self, class: &str) -> Vec<String> {
        let mut direct: HashMap<String, Vec<&str>> = HashMap::new();
        for binary in self.declared.keys() {
            let Some(info) = self.classes.class(binary) else {
                continue;
            };
            for supertype in info.superclass.iter().chain(&info.interfaces) {
                if let TypeRef::Class(supertype) = supertype {
                    direct
                        .entry(supertype.name.clone())
                        .or_default()
                        .push(binary);
                }
            }
        }
        let mut seen: HashSet<&str> = HashSet::from([class]);
        let mut queue = VecDeque::from([class]);
        let mut found = Vec::new();
        while let Some(at) = queue.pop_front() {
            for &sub in direct.get(at).into_iter().flatten() {
                if seen.insert(sub) {
                    found.push(sub.to_string());
                    queue.push_back(sub);
                }
            }
        }
        found
    }

    /// The methods of the sources that override method `at` of `owner`.
    fn overriding(&self, owner: &str, at: usize) -> Vec<Place> {
        let Some(base) = self.method(owner, at) else {
            return Vec::new();
        };
        let fixed = Modifiers::STATIC | Modifiers::PRIVATE | Modifiers::CONSTRUCTOR;
        if base.modifiers.0 & fixed != 0 {
            return Vec::new();
        }
        self.subtypes(owner)
            .iter()
            .flat_map(|sub| {
                let methods = self
                    .classes
                    .class(sub)
                    .map(|info| info.methods.clone())
                    .unwrap_or_default();
                methods
                    .into_iter()
                    .filter(|method| self.overrides(method, &base))
                    .filter_map(|method| self.method_place(sub, &method))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// Whether `method`, of a subtype, overrides `base`: the same name and parameters, as far
    /// as they can be told apart without the subtype's type arguments.
    fn overrides(&self, method: &MethodStub, base: &MethodStub) -> bool {
        method.name == base.name
            && method.modifiers.0 & (Modifiers::STATIC | Modifiers::CONSTRUCTOR) == 0
            && method.parameters.len() == base.parameters.len()
            && method
                .parameters
                .iter()
                .zip(&base.parameters)
                .all(|(a, b)| self.same_parameter(&a.ty, &b.ty))
    }

    /// Whether parameter types may be the same: equal when erased, or one of them a type
    /// variable, which a subtype's type arguments may make anything.
    fn same_parameter(&self, a: &TypeRef, b: &TypeRef) -> bool {
        let variable = |ty: &TypeRef| match ty {
            TypeRef::Variable(_) | TypeRef::Unknown => true,
            TypeRef::Class(class) => self.classes.class(&class.name).is_none(),
            _ => false,
        };
        match (a, b) {
            _ if variable(a) || variable(b) => true,
            (TypeRef::Class(a), TypeRef::Class(b)) => a.name == b.name,
            (TypeRef::Array(a), TypeRef::Array(b)) => self.same_parameter(a, b),
            _ => a == b,
        }
    }

    /// Where type `ty` is declared: a class of the sources, an array's element type, or a type
    /// parameter in scope at `at`.
    fn type_places(&self, ty: &TypeRef, at: Option<(&SourceFile, &SyntaxNode)>) -> Vec<Place> {
        match ty {
            TypeRef::Class(class) => self.class_place(&class.name).into_iter().collect(),
            TypeRef::Array(element) => self.type_places(element, at),
            TypeRef::Variable(name) => at
                .and_then(|(file, node)| Reader::new(self, file).type_parameter(node, name))
                .into_iter()
                .collect(),
            TypeRef::Primitive(_) | TypeRef::Unknown => Vec::new(),
        }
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

/// What a declaration declares.
#[derive(Debug, Clone)]
enum Declared {
    /// A class, by binary name.
    Class(String),
    /// A method of a class of the sources: the class, and where the method is among its
    /// methods.
    Method(String, usize),
    /// A field or a variable of a known type, and the file and node that declare it.
    Typed(TypeRef, (PathBuf, SyntaxNode)),
    TypeParameter,
}

/// `places` without repeats, in their order.
fn unique(places: Vec<Place>) -> Vec<Place> {
    let mut seen = HashSet::new();
    places
        .into_iter()
        .filter(|p| seen.insert((p.path.clone(), p.start)))
        .collect()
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
    /// Type names resolved so far: a file names the same types over and over.
    resolved: RefCell<HashMap<ResolveKey, Resolution>>,
}

/// A type name, the type it is written in and the method type parameters in scope there.
type ResolveKey = (String, Option<TypeId>, Vec<String>);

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
            resolved: RefCell::default(),
        }
    }

    /// The type a node is written in, if it is in one of the file's declared types.
    fn enclosing(&self, node: &SyntaxNode) -> Option<TypeId> {
        node.ancestors()
            .find_map(|n| self.types.get(&(n.kind(), n.text_range())).copied())
    }

    /// The type parameters of the methods and constructors around `node`, innermost first.
    fn method_type_params(node: &SyntaxNode) -> Vec<String> {
        node.ancestors()
            .filter(|n| matches!(n.kind(), METHOD_DECL | CONSTRUCTOR_DECL))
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
        let key = (
            name.to_string(),
            self.enclosing(node),
            Self::method_type_params(node),
        );
        if let Some(found) = self.resolved.borrow().get(&key) {
            return found.clone();
        }
        let found = self.scope.resolve(name, key.1, &key.2);
        self.resolved.borrow_mut().insert(key, found.clone());
        found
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
                    None => self.callee_classes(context, name),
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

    /// The classes whose static members named `name` the file imports: `import static C.name`
    /// and `import static C.*`, single imports first.
    fn static_imports(&self, name: &str) -> Vec<String> {
        let imports = &self.file.tree.imports;
        let single = imports
            .iter()
            .filter(|i| i.is_static && !i.on_demand)
            .filter_map(|i| {
                let (class, member) = i.name.rsplit_once('.')?;
                (member == name)
                    .then(|| self.scope.canonical(class))
                    .flatten()
            });
        let on_demand = imports
            .iter()
            .filter(|i| i.is_static && i.on_demand)
            .filter_map(|i| self.scope.canonical(&i.name));
        single.chain(on_demand).collect()
    }

    /// The field `name` a static import brings in, with its class.
    fn imported_field(&self, name: &str) -> Option<(String, devforge_java_stubs::FieldStub)> {
        self.static_imports(name).into_iter().find_map(|class| {
            match self.members.field(&class, name) {
                FieldLookup::Found(owner, field) if field.modifiers.has(Modifiers::STATIC) => {
                    Some((owner, field))
                }
                _ => None,
            }
        })
    }

    /// The classes an unqualified call of `name` at `node` may mean, nearest first: those
    /// around it, then those whose static methods are imported.
    fn callee_classes(&self, node: &SyntaxNode, name: &str) -> Vec<String> {
        let mut classes = self.enclosing_classes(node);
        classes.extend(self.static_imports(name));
        classes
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
                if let Some((owner, _)) = reader.imported_field(name) {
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
                    if let Some((_, field)) = reader.imported_field(name) {
                        return class_of(&field.ty);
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
                    None => reader.callee_classes(&node, name),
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

#[path = "semantic.rs"]
mod semantic;

#[path = "check.rs"]
mod check;
#[path = "flow.rs"]
mod flow;

#[path = "hover.rs"]
mod hover;
pub use hover::Hover;
#[path = "generate.rs"]
mod generate;
pub use generate::{GenerateAction, GenerateMember, Generated, GeneratedEdit};

#[path = "usages.rs"]
mod usages;

#[path = "rename.rs"]
mod rename;

#[path = "extract.rs"]
pub(crate) mod extract;
#[path = "inline.rs"]
mod inline;
#[path = "safe_delete.rs"]
mod safe_delete;
#[path = "signature.rs"]
mod signature;
pub use safe_delete::Deleting;
#[path = "bugs.rs"]
mod bugs;
#[path = "fixes.rs"]
mod fixes;
#[path = "members.rs"]
mod members;
#[path = "unused.rs"]
mod unused;
pub use fixes::QuickFix;
pub use inline::Inlining;
pub use members::{ClassMember, MemberMove, MemberTarget, MovingMembers};
pub use signature::{NewParameter, NewSignature, Signature, SignatureParameter, Signing};
#[path = "moving.rs"]
mod moving;
pub use extract::{ExtractChoice, ExtractKind, ExtractTarget, Extracting};
pub use moving::Moving;
pub use rename::{Rename, RenameConflict, RenameEdit, RenameTarget, Renaming};

#[path = "hierarchy.rs"]
mod hierarchy;
pub use hierarchy::HierarchyNode;

#[path = "model.rs"]
mod model;
pub use model::{AnnotationModel, MethodModel, TypeModel, VariableModel};

#[path = "complete.rs"]
mod complete;
pub use complete::{Completion, Completions, Edit, InlayHint, SignatureHelp, SignatureInfo};

#[cfg(test)]
#[path = "navigate_test.rs"]
mod tests;
