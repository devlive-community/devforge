//! The colors of names by what they stand for, which the syntax alone cannot tell: types and
//! type parameters, fields and methods (static ones apart), parameters, and what is deprecated.
//!
//! Each body is lowered and its names resolved once, the way going to a declaration resolves
//! one name, so a file is colored in one pass. What cannot be told without inference (a
//! member of a lambda's parameter, say) is left as the syntax colors it.

use std::collections::{BTreeMap, HashSet};

use devforge_java_hir::{Body, Expr, ExprId};
use devforge_java_resolve::{
    BodyNames, ClassPath, FieldLookup, NameRef, Resolution, is_body_owner, node_at,
};
use devforge_java_stubs::{Modifiers, TypeKind};
use devforge_java_syntax::kinds::{
    ANNOTATION_TYPE_DECL, CLASS_BODY, CLASS_DECL, CLASS_TYPE, COMPACT_CONSTRUCTOR_DECL,
    CONSTRUCTOR_DECL, ENUM_BODY, ENUM_CONSTANT, ENUM_DECL, FIELD_DECL, IMPORT_DECL, INTERFACE_DECL,
    LAMBDA_PARAM, LAMBDA_PARAMS, METHOD_DECL, NAME, NEW_EXPR, PARAM, QUALIFIED_NAME,
    RECORD_COMPONENT, RECORD_DECL, SOURCE_FILE, TYPE_PARAM, VARIABLE_DECLARATOR,
};
use devforge_syntax::{SyntaxNode, TextRange};

use super::{Project, Reader, Receiver, SourceFile, Walk, qualified_type_name, takes};
use crate::Highlight;

/// What a name is, as bits; a name may be several (a static deprecated field).
const TYPE: u8 = 1;
const TYPE_PARAMETER: u8 = 1 << 1;
const FIELD: u8 = 1 << 2;
const METHOD: u8 = 1 << 3;
const PARAMETER: u8 = 1 << 4;
const STATIC: u8 = 1 << 5;
const DEPRECATED: u8 = 1 << 6;

/// The style of each bit, in the order they are sent; the editor's theme colors each.
const STYLES: [(u8, &str); 7] = [
    (TYPE, "type"),
    (TYPE_PARAMETER, "type-parameter"),
    (FIELD, "field"),
    (METHOD, "method"),
    (PARAMETER, "parameter"),
    (STATIC, "static"),
    (DEPRECATED, "deprecated"),
];

impl Project {
    /// The colors of the names of `file` by what they stand for; `file` may be newer than the
    /// project's copy of it, or not in the project yet.
    pub fn semantic_highlights(&self, file: &SourceFile) -> Vec<Highlight> {
        self.as_of(file, |project| Colors::new(project, file).all())
    }
}

/// What a member's modifiers add to its color.
fn flags(modifiers: Modifiers) -> u8 {
    let mut found = 0;
    if modifiers.has(Modifiers::STATIC) || modifiers.has(Modifiers::ENUM_CONSTANT) {
        found |= STATIC;
    }
    if modifiers.has(Modifiers::DEPRECATED) {
        found |= DEPRECATED;
    }
    found
}

struct Colors<'a> {
    reader: Reader<'a>,
    file: &'a SourceFile,
    /// What each name is, by its range; the first answer for a range stands.
    marks: BTreeMap<(u32, u32), u8>,
}

impl<'a> Colors<'a> {
    fn new(project: &'a Project, file: &'a SourceFile) -> Self {
        Self {
            reader: Reader::new(project, file),
            file,
            marks: BTreeMap::new(),
        }
    }

    fn mark(&mut self, range: TextRange, what: u8) {
        if what != 0 && !range.is_empty() {
            self.marks
                .entry((range.start().raw(), range.end().raw()))
                .or_insert(what);
        }
    }

    /// The name node of `node`, its first child `NAME`.
    fn name_of(node: &SyntaxNode) -> Option<SyntaxNode> {
        node.children().find(|c| c.kind() == NAME)
    }

    fn all(mut self) -> Vec<Highlight> {
        let root = self.file.root.clone();
        for node in root.descendants() {
            if is_body_owner(&node) {
                self.body(&node);
            }
            match node.kind() {
                CLASS_TYPE => self.class_type(&node),
                NAME => self.declared_name(&node),
                QUALIFIED_NAME if node.parent().is_some_and(|p| p.kind() == IMPORT_DECL) => {
                    self.import(&node);
                }
                _ => {}
            }
        }
        let mut spans: [Vec<u32>; STYLES.len()] = Default::default();
        for (&(start, end), &what) in &self.marks {
            for (index, (bit, _)) in STYLES.iter().enumerate() {
                if what & bit != 0 {
                    spans[index].extend([start, end]);
                }
            }
        }
        STYLES
            .iter()
            .zip(spans)
            .filter(|(_, spans)| !spans.is_empty())
            .map(|(&(_, style), spans)| Highlight { style, spans })
            .collect()
    }

    /// The name of a declaration: of a type, a member, a parameter or a type parameter.
    fn declared_name(&mut self, name: &SyntaxNode) {
        let Some(parent) = name.parent() else {
            return;
        };
        let what = match parent.kind() {
            CLASS_DECL | INTERFACE_DECL | ENUM_DECL | RECORD_DECL | ANNOTATION_TYPE_DECL => {
                let deprecated = self
                    .reader
                    .types
                    .get(&(parent.kind(), parent.text_range()))
                    .is_some_and(|&id| self.file.tree[id].modifiers.has(Modifiers::DEPRECATED));
                TYPE | if deprecated { DEPRECATED } else { 0 }
            }
            CONSTRUCTOR_DECL | COMPACT_CONSTRUCTOR_DECL => TYPE,
            METHOD_DECL => METHOD | self.declared_member(&parent, name, true),
            VARIABLE_DECLARATOR if parent.parent().is_some_and(|p| p.kind() == FIELD_DECL) => {
                FIELD | self.declared_member(&parent, name, false)
            }
            ENUM_CONSTANT => FIELD | STATIC | self.declared_member(&parent, name, false),
            RECORD_COMPONENT => FIELD,
            // `x -> …` names its one parameter directly.
            PARAM | LAMBDA_PARAM | LAMBDA_PARAMS => PARAMETER,
            TYPE_PARAM => TYPE_PARAMETER,
            _ => return,
        };
        self.mark(name.text_range(), what);
    }

    /// What the modifiers of the member declared at `node` add: its class's account of it,
    /// which counts what is implied (an interface's fields are static).
    fn declared_member(&self, node: &SyntaxNode, name: &SyntaxNode, method: bool) -> u8 {
        let reader = &self.reader;
        let Some(class) = reader.enclosing_classes(node).into_iter().next() else {
            return 0;
        };
        let Some(info) = reader.project.classes.class(&class) else {
            return 0;
        };
        let text = name.text().to_string();
        let text = text.trim();
        if method {
            // Among the class's methods of that name, the one declared here.
            let Some(id) = reader.enclosing(node) else {
                return 0;
            };
            let item = &self.file.tree[id];
            let at = item.methods.iter().position(|&m| {
                self.file.tree[m]
                    .ast
                    .and_then(|ast| self.file.map.get(ast))
                    .is_some_and(|(kind, range)| kind == node.kind() && range == node.text_range())
            });
            return at
                .and_then(|at| info.methods.get(at))
                .map_or(0, |m| flags(m.modifiers));
        }
        let mut found = info
            .fields
            .iter()
            .find(|f| f.name == text)
            .map_or(0, |f| flags(f.modifiers));
        if info.kind == TypeKind::Interface || info.kind == TypeKind::Annotation {
            found |= STATIC;
        }
        found
    }

    /// A type where it is written: its own name, or a type parameter's.
    fn class_type(&mut self, node: &SyntaxNode) {
        let Some(name) = Self::name_of(node) else {
            return;
        };
        let written = qualified_type_name(node);
        let what = match self.reader.resolve_name(&written, node) {
            Resolution::Class(binary) => TYPE | self.class_flags(&binary),
            Resolution::Ambiguous(_) => TYPE,
            Resolution::TypeVariable(_) => TYPE_PARAMETER,
            Resolution::NotFound => return,
        };
        self.mark(name.text_range(), what);
    }

    fn class_flags(&self, binary: &str) -> u8 {
        self.reader
            .project
            .classes
            .class(binary)
            .map_or(0, |info| flags(info.modifiers) & DEPRECATED)
    }

    /// The names of an import that are classes, and a static member's.
    fn import(&mut self, qualified: &SyntaxNode) {
        let names: Vec<SyntaxNode> = qualified.children().filter(|c| c.kind() == NAME).collect();
        let mut prefix = String::new();
        let mut class: Option<String> = None;
        for name in names {
            let text = name.text().to_string();
            let text = text.trim();
            if let Some(owner) = &class {
                // After a class: a member type, else a static member.
                let dotted = format!("{prefix}.{text}");
                if let Some(binary) = self.reader.scope.canonical(&dotted) {
                    let what = TYPE | self.class_flags(&binary);
                    self.mark(name.text_range(), what);
                    class = Some(binary);
                } else {
                    let what = self.static_member(owner, text);
                    self.mark(name.text_range(), what);
                }
                prefix = dotted;
                continue;
            }
            prefix = if prefix.is_empty() {
                text.to_string()
            } else {
                format!("{prefix}.{text}")
            };
            if let Some(binary) = self.reader.scope.canonical(&prefix) {
                let what = TYPE | self.class_flags(&binary);
                self.mark(name.text_range(), what);
                class = Some(binary);
            }
        }
    }

    /// A member of `class` named in a static import: its fields, else its methods.
    fn static_member(&self, class: &str, name: &str) -> u8 {
        let members = &self.reader.members;
        if let FieldLookup::Found(_, field) = members.field(class, name) {
            return FIELD | STATIC | flags(field.modifiers);
        }
        let methods = members.methods(class, name);
        if methods.is_empty() {
            return 0;
        }
        METHOD
            | STATIC
            | if methods
                .iter()
                .all(|(_, m)| m.modifiers.has(Modifiers::DEPRECATED))
            {
                DEPRECATED
            } else {
                0
            }
    }

    /// The names a body uses.
    fn body(&mut self, owner: &SyntaxNode) {
        let (body, map) = Body::lower(owner);
        let names = BodyNames::resolve(&body);
        let mut found = Vec::new();
        // Only a local or anonymous class captures variables.
        let captures = owner.ancestors().skip(1).any(|node| match node.kind() {
            NEW_EXPR => node.children().any(|c| c.kind() == CLASS_BODY),
            CLASS_DECL | INTERFACE_DECL | ENUM_DECL | RECORD_DECL | ANNOTATION_TYPE_DECL => node
                .parent()
                .is_some_and(|p| !matches!(p.kind(), CLASS_BODY | ENUM_BODY | SOURCE_FILE)),
            _ => false,
        });
        {
            let walk = Walk {
                reader: &self.reader,
                owner,
                body: &body,
                map: &map,
                names: &names,
            };
            for (expr, _) in body.exprs() {
                if let Some(mark) = Self::used(&walk, expr, captures) {
                    found.push(mark);
                }
            }
        }
        let mut seen = HashSet::new();
        for (range, what) in found {
            if seen.insert(range) {
                self.mark(range, what);
            }
        }
    }

    /// What the name `expr` uses is, with the name's range.
    fn used(walk: &Walk<'_, '_>, expr: ExprId, captures: bool) -> Option<(TextRange, u8)> {
        let reader = walk.reader;
        let (kind, range) = walk.map.expr_syntax(expr)?;
        let node = node_at(&reader.file.root, kind, range)?;
        match &walk.body[expr] {
            Expr::Name(name) => {
                let what = match walk.names.name(expr) {
                    Some(NameRef::Local(pat)) => {
                        let (kind, range) = walk.map.pat_syntax(pat)?;
                        let parameter = match kind {
                            PARAM | LAMBDA_PARAM | LAMBDA_PARAMS => true,
                            // `x -> …`
                            NAME => node_at(&reader.file.root, kind, range)
                                .and_then(|n| n.parent())
                                .is_some_and(|p| p.kind() == LAMBDA_PARAMS),
                            _ => false,
                        };
                        if !parameter {
                            return None;
                        }
                        PARAMETER
                    }
                    Some(NameRef::Outside) | None => {
                        let inherits = |class: &SyntaxNode, name: &str| walk.inherits(class, name);
                        if captures
                            && devforge_java_resolve::Captures::new()
                                .declaration(&reader.file.root, walk.owner, name, &inherits)
                                .is_some()
                        {
                            return None;
                        }
                        if let Some((owner, _)) = reader.enclosing_field(&node, name) {
                            match reader.members.field(&owner, name) {
                                FieldLookup::Found(_, field) => FIELD | flags(field.modifiers),
                                _ => FIELD,
                            }
                        } else if let Some((_, field)) = reader.imported_field(name) {
                            FIELD | flags(field.modifiers)
                        } else {
                            match reader.resolve_name(name, &node) {
                                Resolution::Class(binary) => {
                                    TYPE | Self::deprecated_class(reader, &binary)
                                }
                                Resolution::Ambiguous(_) => TYPE,
                                Resolution::TypeVariable(_) => TYPE_PARAMETER,
                                Resolution::NotFound => return None,
                            }
                        }
                    }
                };
                Some((node.text_range(), what))
            }
            Expr::Field { receiver, name } => {
                let at = Self::name_of(&node)?.text_range();
                let what = match walk.receiver(*receiver)? {
                    Receiver::Class(class) => match reader.members.field(&class, name) {
                        FieldLookup::Found(_, field) => FIELD | flags(field.modifiers),
                        FieldLookup::Ambiguous(_) => FIELD,
                        FieldLookup::NotFound => {
                            let member = reader.members.member_type(&class, name)?;
                            TYPE | Self::deprecated_class(reader, &member)
                        }
                    },
                    Receiver::Package(package) => {
                        match reader.resolve_name(&format!("{package}.{name}"), &node) {
                            Resolution::Class(binary) => {
                                TYPE | Self::deprecated_class(reader, &binary)
                            }
                            _ => return None,
                        }
                    }
                };
                Some((at, what))
            }
            Expr::Call {
                receiver,
                name,
                args,
                ..
            } => {
                let at = Self::name_of(&node)?.text_range();
                let classes = match receiver {
                    Some(receiver) => match walk.receiver(*receiver) {
                        Some(Receiver::Class(class)) => vec![class],
                        _ => Vec::new(),
                    },
                    None => reader.callee_classes(&node, name),
                };
                let methods = classes
                    .iter()
                    .map(|class| reader.members.methods(class, name))
                    .find(|found| !found.is_empty())
                    .unwrap_or_default();
                let matching: Vec<_> = methods
                    .iter()
                    .filter(|(_, m)| takes(m, args.len()))
                    .collect();
                let all = |flag: u32| {
                    !matching.is_empty() && matching.iter().all(|(_, m)| m.modifiers.has(flag))
                };
                let mut what = METHOD;
                if all(Modifiers::STATIC) {
                    what |= STATIC;
                }
                if all(Modifiers::DEPRECATED) {
                    what |= DEPRECATED;
                }
                Some((at, what))
            }
            _ => None,
        }
    }

    fn deprecated_class(reader: &Reader<'_>, binary: &str) -> u8 {
        reader
            .project
            .classes
            .class(binary)
            .map_or(0, |info| flags(info.modifiers) & DEPRECATED)
    }
}

#[cfg(test)]
#[path = "semantic_test.rs"]
mod tests;
