//! Completion: the names that can be written at an offset, from the project's model.
//!
//! The text is read with a placeholder identifier at the offset, so that what is being typed
//! (even nothing, after a `.`) parses as a name. By where that name is:
//!
//! - after `.` in an expression, the members of what is before it: a value's fields and
//!   methods (its class's and those it inherits), a type's static members and member types, a
//!   package's packages and classes;
//! - a simple name in an expression: the variables in scope there, the members of the classes
//!   around it, those imported statically, and the types it sees;
//! - a type: the types it sees, or those of the package or class before its `.`;
//! - an import: packages, classes and, in a static import, static members.
//!
//! Every name of a kind is offered; the editor filters them by what is typed. Private members
//! are offered in their own top-level class only, and classes of other packages when public.
//!
//! Where the code expects a type (a variable's initializer, `return`, an argument, the right
//! of an assignment, `new` in an initializer), what fits it comes first: smart type completion
//! (see [`expected`]). After a value's `.`, postfix templates turn the expression into a
//! statement or another expression: `.var`, `.if`, `.for`, `.null`… (see [`postfix`]).

use std::collections::HashSet;

use devforge_java_hir::{Body, Expr, Pat};
use devforge_java_resolve::{
    BodyNames, ClassInfo, ClassPath, FieldLookup, ImportResolution, NameRef, Resolution,
    binding_name, is_body_owner,
};
use devforge_java_stubs::{FieldStub, MethodStub, Modifiers, TypeArgument, TypeKind, TypeRef};
use devforge_java_syntax::kinds::{
    BLOCK, CATCH_CLAUSE, CLASS_TYPE, COMPACT_CONSTRUCTOR_DECL, CONSTRUCTOR_DECL, DOT, FIELD_ACCESS,
    FOR_EACH_STMT, FOR_STMT, IMPORT_DECL, LAMBDA_EXPR, METHOD_CALL, METHOD_DECL, NAME, NAME_EXPR,
    NEW_EXPR, PACKAGE_DECL, QUALIFIED_NAME, STATIC_KW, SWITCH_GROUP, SWITCH_RULE, TRY_STMT,
    TYPE_PARAM, TYPE_PARAMS, VARIABLE_DECLARATOR,
};
use devforge_syntax::SyntaxNode;

use super::{Project, Reader, Receiver, SourceFile, Walk, ident_at, qualified_type_name};

/// What is put where the user types, to read it as a name.
const PLACEHOLDER: &str = "devforgeCompletionPlaceholder";

/// A name that can be written: `label` shown, `filter` matched against what is typed,
/// `insert` written over the word before the offset (from `start`, in bytes, when given).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Completion {
    pub label: String,
    /// A completion kind by name: `method`, `field`, `variable`, `class`, `module`…
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub insert: String,
    pub filter: String,
    pub deprecated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<usize>,
    /// `insert` is a template with fields to fill in (`${1:name}`, `${0}`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub snippet: bool,
    /// More changes it makes when picked: the `import` of a class not yet imported.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub edits: Vec<Edit>,
}

/// A change of the file: `start..end` (bytes) replaced by `insert`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Edit {
    pub start: usize,
    pub end: usize,
    pub insert: String,
}

/// What can be written at an offset; `incomplete` when typing more may offer what is not
/// here (classes to import are offered by what is typed, and only so many).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct Completions {
    pub items: Vec<Completion>,
    pub incomplete: bool,
}

/// The classes to import offered at once at most.
const IMPORTABLE: usize = 100;

/// The nodes that end where the variables declared in them are seen.
const SCOPES: &[devforge_syntax::SyntaxKind] = &[
    BLOCK,
    FOR_STMT,
    FOR_EACH_STMT,
    CATCH_CLAUSE,
    LAMBDA_EXPR,
    METHOD_DECL,
    CONSTRUCTOR_DECL,
    COMPACT_CONSTRUCTOR_DECL,
    TRY_STMT,
    SWITCH_RULE,
    SWITCH_GROUP,
];

impl Project {
    /// The names that can be written at `offset` (in bytes) of `file`, in the order to offer
    /// them; `file` may be newer than the project's copy of it.
    pub fn complete(&self, file: &SourceFile, offset: usize) -> Vec<Completion> {
        self.completions(file, offset).items
    }

    /// [`Project::complete`], and whether typing more may offer more.
    pub fn completions(&self, file: &SourceFile, offset: usize) -> Completions {
        if !file.text.is_char_boundary(offset) {
            return Completions::default();
        }
        let (before, after) = file.text.split_at(offset);
        let call_follows = after
            .trim_start_matches(|c: char| c.is_alphanumeric() || c == '_' || c == '$')
            .trim_start()
            .starts_with('(');
        let read = SourceFile::parse(file.path.clone(), format!("{before}{PLACEHOLDER}{after}"));
        let collect = |project: &Project| {
            let mut collector = Collector {
                reader: Reader::new(project, &read),
                offset,
                call_follows,
                constructing: false,
                items: Vec::new(),
                types: Vec::new(),
                seen: HashSet::new(),
                incomplete: false,
            };
            collector.collect();
            Completions {
                items: collector.items,
                incomplete: collector.incomplete,
            }
        };
        // Typing in a body changes no declaration: the project's classes stand as they are,
        // and only the file's text is read anew.
        if self
            .file(&read.path)
            .is_some_and(|known| known.tree == read.tree)
        {
            return collect(self);
        }
        self.as_of(&read, collect)
    }
}

struct Collector<'a> {
    reader: Reader<'a>,
    offset: usize,
    /// A `(` follows the name: a method is offered without one.
    call_follows: bool,
    /// The name is the class of a `new`: a class is offered as the type it makes.
    constructing: bool,
    items: Vec<Completion>,
    /// The type of the value of each item, where it has one.
    types: Vec<Option<TypeRef>>,
    incomplete: bool,
    /// What is offered, by kind and name, so that a nearer one hides a farther one.
    seen: HashSet<String>,
}

impl Collector<'_> {
    fn collect(&mut self) {
        let root = self.reader.file.root.clone();
        let Some(token) = ident_at(&root, self.offset + 1) else {
            return;
        };
        if !token.text().contains(PLACEHOLDER) {
            return;
        }
        let name = token.parent();
        if name.kind() != NAME {
            return;
        }
        let Some(context) = name.parent() else {
            return;
        };
        self.constructing = context.kind() == CLASS_TYPE
            && context
                .ancestors()
                .skip(1)
                .find(|n| n.kind() != CLASS_TYPE)
                .is_some_and(|n| n.kind() == NEW_EXPR);
        self.complete_at(&context, &name);
        if let Some(expected) = self.expected(&context) {
            self.rank(&expected);
        }
    }

    fn complete_at(&mut self, context: &SyntaxNode, name: &SyntaxNode) {
        let context = context.clone();
        match context.kind() {
            NAME_EXPR => self.in_scope(&context),
            FIELD_ACCESS | METHOD_CALL => {
                let qualified = context
                    .children_with_tokens()
                    .any(|e| e.kind() == DOT && e.text_range().end() <= name.text_range().start());
                if qualified {
                    self.after_dot(&context);
                } else {
                    self.in_scope(&context);
                }
            }
            CLASS_TYPE => self.type_at(&context),
            QUALIFIED_NAME
                if context
                    .parent()
                    .is_some_and(|parent| parent.kind() == IMPORT_DECL) =>
            {
                self.imported(&context, name);
            }
            _ => {}
        }
    }

    /// After `receiver.` in an expression.
    fn after_dot(&mut self, context: &SyntaxNode) {
        let Some(owner) = context.ancestors().find(is_body_owner) else {
            return;
        };
        let (body, map) = Body::lower(&owner);
        let Some(expr) = map.expr_of(context) else {
            return;
        };
        let receiver = match &body[expr] {
            Expr::Field { receiver, .. }
            | Expr::Call {
                receiver: Some(receiver),
                ..
            } => *receiver,
            _ => return,
        };
        let names = BodyNames::resolve(&body);
        let walk = Walk {
            reader: &self.reader,
            owner: &owner,
            body: &body,
            map: &map,
            names: &names,
        };
        let found = walk.receiver(receiver);
        let is_type = names_type(&walk, receiver);
        let value = !is_type && !matches!(found, Some(Receiver::Package(_)));
        // The receiver as written, parentheses kept: the body drops them.
        let written = context.children().next();
        let postfix = value.then(|| (written, expected::expr_type(&walk, receiver)));
        match &found {
            Some(Receiver::Class(class)) => self.members(class, is_type, context),
            Some(Receiver::Package(package)) => self.package(package),
            None => {}
        }
        if let Some((Some(node), ty)) = postfix {
            self.postfix(&node, ty.as_ref(), context);
        }
    }

    /// A simple name in an expression.
    fn in_scope(&mut self, context: &SyntaxNode) {
        self.variables(context);
        for class in self.reader.enclosing_classes(context) {
            self.members(&class, false, context);
        }
        self.static_imports(context);
        self.visible_types(context);
    }

    /// The variables declared before the offset whose scope reaches it, nearest first: those
    /// of the body around it, then of the bodies around that (a local or anonymous class's).
    fn variables(&mut self, context: &SyntaxNode) {
        let root = self.reader.file.root.clone();
        for owner in context.ancestors().filter(is_body_owner) {
            let (body, map) = Body::lower(&owner);
            let mut found = Vec::new();
            for (pat, declared) in body.pats() {
                let Pat::Bind {
                    name: Some(name),
                    ty,
                    ..
                } = declared
                else {
                    continue;
                };
                if name.contains(PLACEHOLDER) {
                    continue;
                }
                let Some((kind, range)) = map.pat_syntax(pat) else {
                    continue;
                };
                let Some(at) = binding_name(&root, kind, range) else {
                    continue;
                };
                if usize::from(at.end()) > self.offset {
                    continue;
                }
                let node = match root.covering_element(at) {
                    devforge_syntax::NodeOrToken::Node(node) => node,
                    devforge_syntax::NodeOrToken::Token(token) => token.parent(),
                };
                let reaches = node
                    .ancestors()
                    .find(|n| SCOPES.contains(&n.kind()))
                    .is_some_and(|scope| {
                        let range = scope.text_range();
                        usize::from(range.start()) <= self.offset
                            && self.offset <= usize::from(range.end())
                    });
                // Not in its own initializer: `int n = n` reads it unassigned.
                let initializing = node
                    .ancestors()
                    .find(|n| n.kind() == VARIABLE_DECLARATOR)
                    // The declarator of this name, not one around a lambda that binds it.
                    .filter(|declarator| {
                        declarator
                            .children()
                            .find(|c| c.kind() == NAME)
                            .is_some_and(|name| name.text_range() == at)
                    })
                    .is_some_and(|declarator| {
                        let range = declarator.text_range();
                        usize::from(range.start()) <= self.offset
                            && self.offset <= usize::from(range.end())
                    });
                if !reaches || initializing {
                    continue;
                }
                let ty = ty.as_ref().map(|ty| self.reader.resolve_type(ty, &node));
                // The nearest declaration last in the source wins.
                found.push((usize::from(at.start()), name.clone(), ty));
            }
            found.sort_by_key(|(start, ..)| std::cmp::Reverse(*start));
            for (_, name, ty) in found {
                self.offer(
                    format!("v:{name}"),
                    plain(&name, "variable", ty.as_ref().map(type_text)),
                    ty,
                );
            }
        }
    }

    /// The fields and methods of `class` (its own, then those it inherits, nearest first);
    /// for a type, its static ones and its member types.
    fn members(&mut self, class: &str, statics: bool, at: &SyntaxNode) {
        let home = self.home(at);
        let owners: Vec<String> = std::iter::once(class.to_string())
            .chain(self.reader.members.ancestors(class))
            .collect();
        for owner in &owners {
            let Some(info) = self.reader.project.classes.class(owner) else {
                continue;
            };
            let private_ok = top_level(owner) == home;
            for field in &info.fields {
                if (statics && !is_static(field.modifiers))
                    || (field.modifiers.has(Modifiers::PRIVATE) && !private_ok)
                    || field.modifiers.has(Modifiers::SYNTHETIC)
                {
                    continue;
                }
                self.offer(
                    format!("f:{}", field.name),
                    field_item(field),
                    Some(field.ty.clone()),
                );
            }
            for method in &info.methods {
                let fixed = Modifiers::CONSTRUCTOR | Modifiers::SYNTHETIC;
                if method.modifiers.0 & fixed != 0
                    || method.name.starts_with('<')
                    || (statics && !method.modifiers.has(Modifiers::STATIC))
                    || (method.modifiers.has(Modifiers::PRIVATE) && !private_ok)
                {
                    continue;
                }
                let item = self.method_item(method);
                self.offer(
                    format!("m:{}", item.label),
                    item,
                    Some(method.return_type.clone()),
                );
            }
        }
        if statics {
            for owner in &owners {
                let Some(info) = self.reader.project.classes.class(owner) else {
                    continue;
                };
                for name in &info.member_types {
                    self.class(&format!("{owner}${name}"));
                }
            }
        }
    }

    /// The members static imports bring: `import static C.m` those named `m`, `import static
    /// C.*` every static one.
    fn static_imports(&mut self, at: &SyntaxNode) {
        let imports = self.reader.scope.imports().to_vec();
        let home = self.home(at);
        for import in imports {
            let ImportResolution::Static { class, member } = import else {
                continue;
            };
            let owners: Vec<String> = std::iter::once(class.clone())
                .chain(self.reader.members.ancestors(&class))
                .collect();
            for owner in owners {
                let Some(info) = self.reader.project.classes.class(&owner) else {
                    continue;
                };
                let visible = |modifiers: Modifiers, name: &str| {
                    is_static(modifiers)
                        && member.as_deref().is_none_or(|m| m == name)
                        && (!modifiers.has(Modifiers::PRIVATE) || top_level(&owner) == home)
                };
                for field in info.fields.iter().filter(|f| visible(f.modifiers, &f.name)) {
                    self.offer(
                        format!("f:{}", field.name),
                        field_item(field),
                        Some(field.ty.clone()),
                    );
                }
                for method in info
                    .methods
                    .iter()
                    .filter(|m| visible(m.modifiers, &m.name))
                {
                    let item = self.method_item(method);
                    self.offer(
                        format!("m:{}", item.label),
                        item,
                        Some(method.return_type.clone()),
                    );
                }
            }
        }
    }

    /// A type name: after its qualifier's `.`, or any type seen there.
    fn type_at(&mut self, node: &SyntaxNode) {
        let written = qualified_type_name(node);
        let Some((qualifier, _)) = written.rsplit_once('.') else {
            self.visible_types(node);
            return;
        };
        match self.reader.resolve_name(qualifier, node) {
            Resolution::Class(class) => self.member_types(&class),
            _ => self.package(qualifier),
        }
    }

    /// A name of an import: what the package or class before it holds.
    fn imported(&mut self, qualified: &SyntaxNode, name: &SyntaxNode) {
        let prefix: Vec<String> = qualified
            .children()
            .filter(|c| c.kind() == NAME)
            .take_while(|c| c.text_range().start() < name.text_range().start())
            .map(|c| c.text().to_string().trim().to_string())
            .collect();
        let dotted = prefix.join(".");
        let is_static = qualified
            .parent()
            .is_some_and(|import| import.children_with_tokens().any(|e| e.kind() == STATIC_KW));
        match self.reader.scope.canonical(&dotted) {
            Some(class) if !dotted.is_empty() => {
                self.member_types(&class);
                if is_static {
                    let at = qualified.clone();
                    self.members(&class, true, &at);
                }
            }
            _ => self.package(&dotted),
        }
    }

    /// The types a name sees: member types of the classes around it, type parameters, the
    /// file's types, those imported, those of its package and of `java.lang`.
    fn visible_types(&mut self, at: &SyntaxNode) {
        for class in self.reader.enclosing_classes(at) {
            self.member_types(&class);
        }
        let parameters: Vec<String> = at
            .ancestors()
            .flat_map(|ancestor| {
                ancestor
                    .children()
                    .filter(|c| c.kind() == TYPE_PARAMS)
                    .flat_map(|params| params.children().filter(|p| p.kind() == TYPE_PARAM))
                    .filter_map(|p| p.children().find(|c| c.kind() == NAME))
                    .map(|n| n.text().to_string().trim().to_string())
                    .collect::<Vec<_>>()
            })
            .collect();
        for name in parameters {
            self.offer(
                format!("t:{name}"),
                plain(&name, "typeParameter", None),
                None,
            );
        }
        let tree = &self.reader.file.tree;
        let top: Vec<String> = tree
            .top_level
            .iter()
            .map(|&id| self.reader.scope.binary_name(id))
            .collect();
        for class in top {
            self.class(&class);
        }
        let imports = self.reader.scope.imports().to_vec();
        for import in &imports {
            if let ImportResolution::Class(class) = import {
                self.class(class);
            }
        }
        let package = tree.package.clone().unwrap_or_default();
        for class in self.reader.project.classes.classes_in(&package) {
            self.class(&class);
        }
        for import in &imports {
            match import {
                ImportResolution::Package(package) => self.public_classes(package),
                ImportResolution::Members(class) => self.member_types(class),
                ImportResolution::Module(packages) => {
                    for package in packages {
                        self.public_classes(package);
                    }
                }
                _ => {}
            }
        }
        self.public_classes("java.lang");
        self.importable();
    }

    /// The public classes of other packages the file does not see yet, by what is typed: each
    /// imports itself when picked.
    fn importable(&mut self) {
        let text = &self.reader.file.text;
        let typed: String = text[..self.offset]
            .chars()
            .rev()
            .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        // Nothing typed would offer every class: they come with the first letter.
        if typed.is_empty() {
            self.incomplete = true;
            return;
        }
        let wanted = typed.to_lowercase();
        let classes = &self.reader.project.classes;
        let own = self.reader.file.tree.package.clone().unwrap_or_default();
        let mut found: Vec<&str> = classes
            .top_level_classes()
            .filter(|binary| {
                let (package, simple) = binary.rsplit_once('.').unwrap_or(("", binary));
                !package.is_empty()
                    && package != own
                    && package != "java.lang"
                    && matches_typed(simple, &wanted)
                    && !self.seen.contains(&format!("t:{simple}"))
                    && classes.exported(package)
                    && classes
                        .class(binary)
                        .is_none_or(|info| info.modifiers.has(Modifiers::PUBLIC))
            })
            .collect();
        let simple = |binary: &str| {
            binary
                .rsplit_once('.')
                .map_or(binary, |(_, s)| s)
                .to_string()
        };
        // Those that start with what is typed as typed first, then the shorter names.
        found.sort_by_key(|binary| {
            let name = simple(binary);
            (!name.starts_with(&typed), name.len(), binary.to_string())
        });
        if found.len() > IMPORTABLE {
            found.truncate(IMPORTABLE);
            self.incomplete = true;
        }
        let found: Vec<String> = found.into_iter().map(str::to_string).collect();
        let mut offered = HashSet::new();
        for binary in found {
            let name = simple(&binary);
            let before = self.items.len();
            // Two classes of one name: both are offered, each with its package.
            let key = if offered.insert(name.clone()) {
                format!("t:{name}")
            } else {
                format!("t:{binary}")
            };
            self.class_as(&binary, key);
            if self.items.len() > before {
                let edit = self.import_edit(&binary);
                if let Some(item) = self.items.last_mut() {
                    item.edits = vec![edit];
                }
            }
        }
    }

    /// The edit that imports class `binary`.
    fn import_edit(&self, binary: &str) -> Edit {
        import_edits(&self.reader.file.root, &[binary.to_string()])
            .pop()
            .unwrap_or(Edit {
                start: 0,
                end: 0,
                insert: String::new(),
            })
    }

    /// The member types of `class`, its own and those it inherits.
    fn member_types(&mut self, class: &str) {
        let owners: Vec<String> = std::iter::once(class.to_string())
            .chain(self.reader.members.ancestors(class))
            .collect();
        for owner in owners {
            let Some(info) = self.reader.project.classes.class(&owner) else {
                continue;
            };
            for name in &info.member_types {
                self.class(&format!("{owner}${name}"));
            }
        }
    }

    /// The packages under `package` and its public classes.
    fn package(&mut self, package: &str) {
        for sub in self.reader.project.classes.packages_in(package) {
            let name = sub.rsplit('.').next().unwrap_or(&sub).to_string();
            self.offer(format!("p:{name}"), plain(&name, "module", None), None);
        }
        self.public_classes(package);
    }

    fn public_classes(&mut self, package: &str) {
        for class in self.reader.project.classes.classes_in(package) {
            let public = self
                .reader
                .project
                .classes
                .class(&class)
                .is_none_or(|info| info.modifiers.has(Modifiers::PUBLIC));
            if public {
                self.class(&class);
            }
        }
    }

    /// The class `binary`, by its simple name.
    fn class(&mut self, binary: &str) {
        let simple = binary.rsplit(['.', '$']).next().unwrap_or(binary);
        self.class_as(binary, format!("t:{simple}"));
    }

    /// The class `binary`, unless one offered under `key` came first.
    fn class_as(&mut self, binary: &str, key: String) {
        let (container, simple) = match binary.rsplit_once('$') {
            Some((outer, simple)) => (outer.replace('$', "."), simple),
            None => match binary.rsplit_once('.') {
                Some((package, simple)) => (package.to_string(), simple),
                None => (String::new(), binary),
            },
        };
        // Anonymous and local classes have no name to write.
        if simple.is_empty() || simple.starts_with(|c: char| c.is_ascii_digit()) {
            return;
        }
        let info: Option<std::sync::Arc<ClassInfo>> = self.reader.project.classes.class(binary);
        let kind = match info.as_ref().map(|i| i.kind) {
            Some(TypeKind::Interface | TypeKind::Annotation) => "interface",
            Some(TypeKind::Enum) => "enum",
            _ => "class",
        };
        let deprecated = info
            .as_ref()
            .is_some_and(|i| i.modifiers.has(Modifiers::DEPRECATED));
        let mut item = plain(simple, kind, (!container.is_empty()).then_some(container));
        item.deprecated = deprecated;
        let ty = self
            .constructing
            .then(|| TypeRef::Class(devforge_java_stubs::ClassRef::named(binary)));
        self.offer(key, item, ty);
    }

    fn method_item(&self, method: &MethodStub) -> Completion {
        let varargs = method.modifiers.has(Modifiers::VARARGS);
        let count = method.parameters.len();
        let parameters: Vec<String> = method
            .parameters
            .iter()
            .enumerate()
            .map(|(index, parameter)| {
                let ty = match (&parameter.ty, varargs && index + 1 == count) {
                    (TypeRef::Array(element), true) => format!("{}...", type_text(element)),
                    (ty, _) => type_text(ty),
                };
                match &parameter.name {
                    Some(name) => format!("{ty} {name}"),
                    None => ty,
                }
            })
            .collect();
        // The arguments are typed between the parentheses; Tab leaves them.
        let (insert, snippet) = if self.call_follows {
            (method.name.clone(), false)
        } else if parameters.is_empty() {
            (format!("{}()", method.name), false)
        } else {
            (format!("{}(${{1}})${{0}}", method.name), true)
        };
        Completion {
            label: format!("{}({})", method.name, parameters.join(", ")),
            kind: "method",
            detail: Some(type_text(&method.return_type)),
            insert,
            filter: method.name.clone(),
            deprecated: method.modifiers.has(Modifiers::DEPRECATED),
            start: None,
            snippet,
            edits: Vec::new(),
        }
    }

    /// The top-level class the code at `at` is in, by binary name.
    fn home(&self, at: &SyntaxNode) -> String {
        self.reader
            .enclosing_classes(at)
            .last()
            .map(|class| top_level(class).to_string())
            .unwrap_or_default()
    }

    /// Offers `item`, whose value is of type `ty`, unless one of the same key came first.
    fn offer(&mut self, key: String, item: Completion, ty: Option<TypeRef>) {
        if item.label.contains(PLACEHOLDER) {
            return;
        }
        if self.seen.insert(key) {
            self.items.push(item);
            self.types.push(ty);
        }
    }

    /// Puts the items whose type fits `expected` first, each group in its order.
    fn rank(&mut self, expected: &TypeRef) {
        let items = std::mem::take(&mut self.items);
        let types = std::mem::take(&mut self.types);
        let (fitting, rest): (Vec<_>, Vec<_>) =
            items.into_iter().zip(types).partition(|(_, ty)| {
                ty.as_ref()
                    .is_some_and(|ty| expected::fits(&self.reader, ty, expected))
            });
        for (item, ty) in fitting.into_iter().chain(rest) {
            self.items.push(item);
            self.types.push(ty);
        }
    }
}

/// Whether `expr`, the receiver of a member, names a type (its static members are meant)
/// rather than a value.
fn names_type(walk: &Walk<'_, '_>, expr: devforge_java_hir::ExprId) -> bool {
    let reader = walk.reader;
    let Some(node) = walk.node(expr) else {
        return false;
    };
    match &walk.body[expr] {
        Expr::Name(name) => {
            !matches!(walk.names.name(expr), Some(NameRef::Local(_)))
                && reader.enclosing_field(&node, name).is_none()
                && reader.imported_field(name).is_none()
                && matches!(reader.resolve_name(name, &node), Resolution::Class(_))
        }
        Expr::Field { receiver, name } => match walk.receiver(*receiver) {
            Some(Receiver::Class(class)) => {
                matches!(reader.members.field(&class, name), FieldLookup::NotFound)
                    && reader.members.member_type(&class, name).is_some()
            }
            Some(Receiver::Package(package)) => matches!(
                reader.resolve_name(&format!("{package}.{name}"), &node),
                Resolution::Class(_)
            ),
            None => false,
        },
        _ => false,
    }
}

/// Whether the simple name `simple` matches `wanted` (typed, in lower case): its first letter,
/// then the rest in order, as the editor matches.
fn matches_typed(simple: &str, wanted: &str) -> bool {
    let mut name = simple.chars().flat_map(char::to_lowercase);
    let mut wanted = wanted.chars();
    let Some(first) = wanted.next() else {
        return true;
    };
    if name.next() != Some(first) {
        return false;
    }
    wanted.all(|c| name.any(|n| n == c))
}

/// An item that writes its label.
fn plain(label: &str, kind: &'static str, detail: Option<String>) -> Completion {
    Completion {
        label: label.to_string(),
        kind,
        detail,
        insert: label.to_string(),
        filter: label.to_string(),
        deprecated: false,
        start: None,
        snippet: false,
        edits: Vec::new(),
    }
}

fn field_item(field: &FieldStub) -> Completion {
    let modifiers = field.modifiers;
    let kind = if modifiers.has(Modifiers::ENUM_CONSTANT) {
        "enumMember"
    } else if is_static(modifiers) && modifiers.has(Modifiers::FINAL) {
        "constant"
    } else {
        "field"
    };
    let mut item = plain(&field.name, kind, Some(type_text(&field.ty)));
    item.deprecated = modifiers.has(Modifiers::DEPRECATED);
    item
}

/// Whether a member is static: declared so, or an enum constant.
fn is_static(modifiers: Modifiers) -> bool {
    modifiers.has(Modifiers::STATIC) || modifiers.has(Modifiers::ENUM_CONSTANT)
}

/// The top-level class of the class `binary`.
fn top_level(binary: &str) -> &str {
    binary.split('$').next().unwrap_or(binary)
}

/// The edits that import the classes `binaries` (binary names, in order) in the file of
/// `root`: each among the file's imports in their order, else after its package; imports
/// that go to the same place make one edit.
pub(super) fn import_edits(root: &SyntaxNode, binaries: &[String]) -> Vec<Edit> {
    let imports: Vec<SyntaxNode> = root
        .children()
        .filter(|c| c.kind() == IMPORT_DECL)
        .collect();
    let name = |import: &SyntaxNode| {
        import
            .children()
            .find(|c| c.kind() == QUALIFIED_NAME)
            .map(|n| n.text().to_string().split_whitespace().collect::<String>())
            .unwrap_or_default()
    };
    let is_static =
        |import: &SyntaxNode| import.children_with_tokens().any(|e| e.kind() == STATIC_KW);
    // Where each goes: before an import, after the last, or after the package.
    let mut places: Vec<(usize, u8, Vec<String>)> = Vec::new();
    for binary in binaries {
        let line = format!("import {};", binary.replace('$', "."));
        let place = if let Some(next) = imports
            .iter()
            .find(|import| !is_static(import) && name(import).as_str() > binary.as_str())
        {
            (usize::from(next.text_range().start()), 0)
        } else if let Some(last) = imports
            .iter()
            .rfind(|import| !is_static(import))
            .or(imports.last())
        {
            (usize::from(last.text_range().end()), 1)
        } else {
            match root.children().find(|c| c.kind() == PACKAGE_DECL) {
                Some(package) => (usize::from(package.text_range().end()), 2),
                None => (0, 3),
            }
        };
        match places.iter_mut().find(|(at, how, _)| (*at, *how) == place) {
            Some((_, _, lines)) => lines.push(line),
            None => places.push((place.0, place.1, vec![line])),
        }
    }
    places.sort_by_key(|(at, how, _)| (*at, *how));
    let text = root.text().to_string();
    places
        .into_iter()
        .map(|(at, how, lines)| {
            let lines = lines.join("\n");
            let insert = match how {
                0 => format!("{lines}\n"),
                1 => format!("\n{lines}"),
                // A blank line after, unless one follows the package already.
                2 if text[at..].starts_with("\n\n") || text[at..].starts_with("\r\n\r\n") => {
                    format!("\n\n{lines}")
                }
                2 => format!("\n\n{lines}\n"),
                _ => format!("{lines}\n\n"),
            };
            Edit {
                start: at,
                end: at,
                insert,
            }
        })
        .collect()
}

/// A type as Java writes it, classes by simple name: `List<String>`, `int[]`, `Map.Entry`.
pub fn type_text(ty: &TypeRef) -> String {
    match ty {
        TypeRef::Class(class) => {
            let simple = class.name.rsplit('.').next().unwrap_or(&class.name);
            let mut text = simple.replace('$', ".");
            if !class.arguments.is_empty() {
                let arguments: Vec<String> = class
                    .arguments
                    .iter()
                    .map(|argument| match argument {
                        TypeArgument::Type(ty) => type_text(ty),
                        TypeArgument::Any => "?".to_string(),
                        TypeArgument::Extends(ty) => format!("? extends {}", type_text(ty)),
                        TypeArgument::Super(ty) => format!("? super {}", type_text(ty)),
                    })
                    .collect();
                text.push('<');
                text.push_str(&arguments.join(", "));
                text.push('>');
            }
            text
        }
        TypeRef::Array(element) => format!("{}[]", type_text(element)),
        TypeRef::Primitive(primitive) => format!("{primitive:?}").to_lowercase(),
        TypeRef::Variable(name) => name.clone(),
        TypeRef::Unknown => "?".to_string(),
    }
}

#[path = "expected.rs"]
pub(super) mod expected;
#[path = "params.rs"]
mod params;
#[path = "postfix.rs"]
mod postfix;

pub use params::{InlayHint, SignatureHelp, SignatureInfo};

#[cfg(test)]
#[path = "complete_test.rs"]
mod tests;
