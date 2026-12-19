//! Pull members up into a superclass or interface, and push them down into the subclasses.
//!
//! A member pulled up leaves its class, or with `abstract` stays there and leaves an abstract
//! declaration above. A member pushed down is written into each direct subclass of the
//! sources, or with `abstract` leaves an abstract declaration behind. The imports a moved
//! member needs follow it.

use std::collections::{BTreeSet, HashSet};

use devforge_java_resolve::ClassPath;
use devforge_java_stubs::TypeRef;
use devforge_java_syntax::kinds::{
    ABSTRACT_KW, ANNOTATION, BLOCK, BLOCK_COMMENT, CLASS_BODY, CLASS_DECL, DEFAULT_KW, DOC_COMMENT,
    FIELD_DECL, FINAL_KW, IDENT, IMPORT_DECL, INTERFACE_DECL, LINE_COMMENT, METHOD_DECL, MODIFIERS,
    NAME, NATIVE_KW, PARAM, PARAM_LIST, PRIVATE_KW, PROTECTED_KW, PUBLIC_KW, QUALIFIED_NAME,
    R_CURLY, STAR, STATIC_KW, SYNCHRONIZED_KW, VARIABLE_DECLARATOR, WHITESPACE,
};
use devforge_syntax::{NodeOrToken, SyntaxNode, TextRange};

use super::extract::method::{indent_unit, reindent};
use super::inline::{Edits, conflict};
use super::moving::package_of;
use super::{Place, Project, Rename, SourceFile, ident_at, place};

/// A field or method of a class, as pull up and push down offer it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassMember {
    /// Where its declaration starts (bytes): how a move names it.
    pub id: usize,
    /// `field` or `method`.
    pub kind: &'static str,
    /// Its name; a method's with its parameter types.
    pub name: String,
    /// Whether it is a method that may stay with an abstract declaration where it was or goes.
    pub can_be_abstract: bool,
    /// Whether the offset asked about is in it.
    pub selected: bool,
}

/// A class members can go to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberTarget {
    pub binary: String,
    pub interface: bool,
}

/// What pulling up or pushing down at an offset can do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MovingMembers {
    Target {
        /// The class the members are in, by binary name.
        class: String,
        members: Vec<ClassMember>,
        /// Pulling up: the superclass and interfaces of the sources, one to choose. Pushing
        /// down: the direct subclasses of the sources, every one of them.
        targets: Vec<MemberTarget>,
    },
    /// Why it cannot: a message key of the plugin.
    Problem(&'static str),
    Nothing,
}

/// The members to move, and how.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberMove {
    pub up: bool,
    /// The ids of the members.
    pub members: Vec<usize>,
    /// Pulling up: the class to pull them into.
    pub target: Option<String>,
    /// The ids of the methods that keep (pulling up) or leave (pushing down) their body and
    /// get an abstract declaration on the other side.
    pub abstract_members: Vec<usize>,
}

/// The class members move from.
struct From<'a> {
    file: &'a SourceFile,
    binary: String,
    node: SyntaxNode,
    members: Vec<SyntaxNode>,
}

/// A class members move to.
struct To<'a> {
    file: &'a SourceFile,
    binary: String,
    node: SyntaxNode,
    interface: bool,
}

impl Project {
    /// The members of the class at `offset` (bytes) of `file` and where they can go.
    pub fn prepare_members(&self, file: &SourceFile, offset: usize, up: bool) -> MovingMembers {
        self.as_of(file, |project| {
            let from = match project.members_from(file, offset) {
                Ok(Some(from)) => from,
                Ok(None) => return MovingMembers::Nothing,
                Err(problem) => return MovingMembers::Problem(problem),
            };
            let targets = project.member_targets(&from.binary, up);
            if targets.is_empty() {
                return MovingMembers::Problem(if up {
                    "java.members.no-superclass"
                } else {
                    "java.members.no-subclass"
                });
            }
            let members = from
                .members
                .iter()
                .map(|member| {
                    let range = member.text_range();
                    ClassMember {
                        id: usize::from(range.start()),
                        kind: if member.kind() == METHOD_DECL {
                            "method"
                        } else {
                            "field"
                        },
                        name: member_name(member),
                        can_be_abstract: member.kind() == METHOD_DECL
                            && has_body(member)
                            && !has(member, STATIC_KW)
                            && !has(member, PRIVATE_KW),
                        selected: range.contains_inclusive(to_size(offset)),
                    }
                })
                .collect();
            MovingMembers::Target {
                class: from.binary,
                members,
                targets: targets
                    .into_iter()
                    .map(|to| MemberTarget {
                        binary: to.binary,
                        interface: to.interface,
                    })
                    .collect(),
            }
        })
    }

    /// The edits that pull up or push down the members `asked` of the class at `offset`.
    pub fn move_members(
        &self,
        file: &SourceFile,
        offset: usize,
        asked: &MemberMove,
    ) -> Result<Rename, &'static str> {
        self.as_of(file, |project| {
            let from = project
                .members_from(file, offset)?
                .ok_or("java.members.nothing")?;
            let moved: Vec<SyntaxNode> = asked
                .members
                .iter()
                .map(|id| {
                    from.members
                        .iter()
                        .find(|m| usize::from(m.text_range().start()) == *id)
                        .cloned()
                        .ok_or("java.members.changed")
                })
                .collect::<Result<_, _>>()?;
            if moved.is_empty() {
                return Err("java.members.none");
            }
            let abstracts: HashSet<usize> = asked.abstract_members.iter().copied().collect();
            let targets = project.member_targets(&from.binary, asked.up);
            if asked.up {
                let wanted = asked
                    .target
                    .as_deref()
                    .ok_or("java.members.no-superclass")?;
                let to = targets
                    .into_iter()
                    .find(|t| t.binary == wanted)
                    .ok_or("java.members.no-superclass")?;
                Ok(project.pull_up(&from, &moved, &abstracts, &to))
            } else {
                if targets.is_empty() {
                    return Err("java.members.no-subclass");
                }
                project.push_down(&from, &moved, &abstracts, &targets)
            }
        })
    }

    fn pull_up(
        &self,
        from: &From<'_>,
        moved: &[SyntaxNode],
        abstracts: &HashSet<usize>,
        to: &To<'_>,
    ) -> Rename {
        let mut edits = Edits::default();
        let is_abstract = |m: &SyntaxNode| {
            m.kind() == METHOD_DECL && abstracts.contains(&usize::from(m.text_range().start()))
        };
        let class = display(&to.binary);
        if moved.iter().any(is_abstract) && !to.interface && !has(&to.node, ABSTRACT_KW) {
            edits.conflicts.push(conflict(
                "error",
                "java.members.not-abstract",
                vec![("class", class.clone())],
                None,
            ));
        }
        // Members it uses that stay behind: an error, but for those that keep their body.
        let leaving: Vec<&SyntaxNode> = moved.iter().filter(|m| !is_abstract(m)).collect();
        self.uses_staying(from, moved, &leaving, false, &mut edits);
        let mut written = Vec::new();
        for member in moved {
            let name = member_name(member);
            if self.declares(&to.binary, member) {
                edits.conflicts.push(conflict(
                    "error",
                    "java.members.exists",
                    vec![("name", name.clone()), ("class", class.clone())],
                    None,
                ));
            }
            if to.interface
                && member.kind() == FIELD_DECL
                && !(has(member, STATIC_KW) && has(member, FINAL_KW))
            {
                edits.conflicts.push(conflict(
                    "error",
                    "java.members.interface-field",
                    vec![("name", name.clone())],
                    None,
                ));
            }
            if is_abstract(member)
                || (to.interface && member.kind() == METHOD_DECL && !has_body(member))
            {
                written.push(declaration(member, to.interface));
                // The body stays: it overrides the declaration now, publicly in an interface.
                let start = member.text_range().start();
                let mut first = String::new();
                if !annotated(member, "Override") {
                    first = format!("@Override\n{}", line_indent(&from.file.text, member));
                }
                if to.interface && !has(member, PUBLIC_KW) {
                    match visibility(member, PUBLIC_KW) {
                        // Where the annotation goes too: one edit.
                        (range, text) if range == TextRange::empty(start) => first.push_str(&text),
                        (range, text) => edits.replace(from.file, range, text),
                    }
                }
                if !first.is_empty() {
                    edits.replace(from.file, TextRange::empty(start), first);
                }
                continue;
            }
            let used_behind =
                has(member, PRIVATE_KW) && self.used_outside(from.file, member, moved);
            written.push(full_text(from.file, member, to.interface, used_behind));
            edits.remove_declaration(from.file, member);
        }
        let leaving_nodes: Vec<SyntaxNode> = leaving.into_iter().cloned().collect();
        insert_members(to.file, &to.node, &written, &mut edits);
        self.import_for(from.file, &leaving_nodes, to.file, &mut edits);
        edits.finish()
    }

    fn push_down(
        &self,
        from: &From<'_>,
        moved: &[SyntaxNode],
        abstracts: &HashSet<usize>,
        targets: &[To<'_>],
    ) -> Result<Rename, &'static str> {
        let mut edits = Edits::default();
        let keeps = |m: &SyntaxNode| {
            m.kind() == METHOD_DECL && abstracts.contains(&usize::from(m.text_range().start()))
        };
        if moved.iter().any(keeps)
            && !has(&from.node, ABSTRACT_KW)
            && from.node.kind() != INTERFACE_DECL
        {
            edits.conflicts.push(conflict(
                "error",
                "java.members.not-abstract",
                vec![("class", display(&from.binary))],
                None,
            ));
        }
        // What they use of their class must be there for the subclasses: not private.
        self.uses_staying(
            from,
            moved,
            &moved.iter().collect::<Vec<_>>(),
            true,
            &mut edits,
        );
        let below: Vec<(&std::path::Path, TextRange)> = targets
            .iter()
            .map(|t| (t.file.path.as_path(), t.node.text_range()))
            .collect();
        for member in moved {
            let name = member_name(member);
            if member.kind() == METHOD_DECL && !has_body(member) {
                edits.conflicts.push(conflict(
                    "error",
                    "java.members.abstract",
                    vec![("name", name.clone())],
                    None,
                ));
                continue;
            }
            if !keeps(member) {
                // Used where only this class is known: those uses would break.
                for usage in self.member_usages(from.file, member) {
                    let in_moved = usage.path == from.file.path
                        && moved.iter().any(|m| contains(m.text_range(), &usage));
                    let in_below = below
                        .iter()
                        .any(|(path, range)| *path == usage.path && contains(*range, &usage));
                    if !in_moved && !in_below {
                        edits.conflicts.push(conflict(
                            "error",
                            "java.members.used",
                            vec![("name", name.clone())],
                            Some(usage),
                        ));
                    }
                }
            }
        }
        for to in targets {
            let mut written = Vec::new();
            let mut needed = Vec::new();
            for member in moved {
                if member.kind() == METHOD_DECL && !has_body(member) {
                    continue;
                }
                if self.declares(&to.binary, member) {
                    edits.conflicts.push(conflict(
                        "warning",
                        "java.members.kept",
                        vec![
                            ("name", member_name(member)),
                            ("class", display(&to.binary)),
                        ],
                        None,
                    ));
                    continue;
                }
                let mut text = full_text(from.file, member, to.interface, false);
                if keeps(member) && !annotated(member, "Override") {
                    text = format!("@Override\n{text}");
                }
                written.push(text);
                needed.push(member.clone());
            }
            insert_members(to.file, &to.node, &written, &mut edits);
            self.import_for(from.file, &needed, to.file, &mut edits);
        }
        for member in moved {
            if member.kind() == METHOD_DECL && !has_body(member) {
                continue;
            }
            if keeps(member) {
                let text = declaration(member, from.node.kind() == INTERFACE_DECL);
                edits.replace(from.file, member.text_range(), text);
            } else {
                edits.remove_declaration(from.file, member);
            }
        }
        Ok(edits.finish())
    }

    /// The class at `offset` and its fields and methods.
    fn members_from<'a>(
        &'a self,
        file: &SourceFile,
        offset: usize,
    ) -> Result<Option<From<'a>>, &'static str> {
        let Some(source) = self.file(&file.path) else {
            return Ok(None);
        };
        let at = to_size(offset.min(source.text.len()));
        let element = source.root.token_at_offset(at).right_biased();
        let Some(token) = element else {
            return Ok(None);
        };
        let Some(node) = token
            .parent()
            .ancestors()
            .find(|n| matches!(n.kind(), CLASS_DECL | INTERFACE_DECL))
        else {
            return Err("java.members.no-class");
        };
        let binary = self
            .binary_of(source, &node)
            .ok_or("java.members.no-class")?;
        let members = node
            .children()
            .find(|c| c.kind() == CLASS_BODY)
            .map(|body| {
                body.children()
                    .filter(|c| matches!(c.kind(), FIELD_DECL | METHOD_DECL))
                    .collect()
            })
            .unwrap_or_default();
        Ok(Some(From {
            file: source,
            binary,
            node,
            members,
        }))
    }

    /// The binary name of the class `node` of `file` declares.
    fn binary_of(&self, file: &SourceFile, node: &SyntaxNode) -> Option<String> {
        let name = node.children().find(|c| c.kind() == NAME)?;
        let place = place(file, name.text_range())?;
        self.declared
            .keys()
            .find(|binary| self.class_place(binary).as_ref() == Some(&place))
            .cloned()
    }

    /// Where members of `binary` can go: up, its superclass and interfaces of the sources;
    /// down, the classes of the sources that extend or implement it directly.
    fn member_targets(&self, binary: &str, up: bool) -> Vec<To<'_>> {
        let names: Vec<String> = if up {
            self.classes
                .class(binary)
                .map(|info| {
                    info.superclass
                        .iter()
                        .chain(&info.interfaces)
                        .filter_map(|t| match t {
                            TypeRef::Class(c) => Some(c.name.clone()),
                            _ => None,
                        })
                        .collect()
                })
                .unwrap_or_default()
        } else {
            let mut subs: Vec<String> = self
                .subtypes(binary)
                .into_iter()
                .filter(|sub| {
                    self.classes.class(sub).is_some_and(|info| {
                        info.superclass
                            .iter()
                            .chain(&info.interfaces)
                            .any(|t| matches!(t, TypeRef::Class(c) if c.name == binary))
                    })
                })
                .collect();
            subs.sort();
            subs
        };
        names
            .into_iter()
            .filter_map(|name| {
                let place = self.class_place(&name)?;
                let file = self.file(&place.path)?;
                let node = ident_at(&file.root, place.start)?.parent().parent()?;
                let interface = node.kind() == INTERFACE_DECL;
                (matches!(node.kind(), CLASS_DECL | INTERFACE_DECL)).then(|| To {
                    file,
                    binary: name,
                    node,
                    interface,
                })
            })
            .collect()
    }

    /// Errors for the members of `from` that stay where they are and that `users` use: all
    /// of them, or with `private_only` those that are private.
    fn uses_staying(
        &self,
        from: &From<'_>,
        moved: &[SyntaxNode],
        users: &[&SyntaxNode],
        private_only: bool,
        edits: &mut Edits,
    ) {
        let mut reported = HashSet::new();
        for staying in from.members.iter().filter(|m| !moved.contains(m)) {
            if private_only && !has(staying, PRIVATE_KW) {
                continue;
            }
            for usage in self.member_usages(from.file, staying) {
                let used = usage.path == from.file.path
                    && users.iter().any(|u| contains(u.text_range(), &usage));
                let name = member_name(staying);
                if used && reported.insert(name.clone()) {
                    edits.conflicts.push(conflict(
                        "error",
                        if private_only {
                            "java.members.private"
                        } else {
                            "java.members.uses"
                        },
                        vec![("name", name)],
                        Some(usage),
                    ));
                }
            }
        }
    }

    /// Where the member declared by `member` (each of a field declaration's names) is used.
    fn member_usages(&self, file: &SourceFile, member: &SyntaxNode) -> Vec<Place> {
        let names: Vec<SyntaxNode> = match member.kind() {
            FIELD_DECL => member
                .children()
                .filter(|c| c.kind() == VARIABLE_DECLARATOR)
                .filter_map(|d| d.children().find(|c| c.kind() == NAME))
                .collect(),
            _ => member.children().filter(|c| c.kind() == NAME).collect(),
        };
        let mut found = Vec::new();
        for name in names {
            let start = usize::from(name.text_range().start());
            found.extend(
                self.usages_in(file, start)
                    .into_iter()
                    .filter(|p| !(p.path == file.path && contains(member.text_range(), p))),
            );
        }
        found
    }

    /// Whether `member` is used in `file` outside the members `moved`.
    fn used_outside(&self, file: &SourceFile, member: &SyntaxNode, moved: &[SyntaxNode]) -> bool {
        self.member_usages(file, member).iter().any(|usage| {
            !(usage.path == file.path && moved.iter().any(|m| contains(m.text_range(), usage)))
        })
    }

    /// Whether the class `binary` declares a member named as `member`: a field of its name,
    /// a method of its name and number of parameters.
    fn declares(&self, binary: &str, member: &SyntaxNode) -> bool {
        let Some(info) = self.classes.class(binary) else {
            return false;
        };
        if member.kind() == FIELD_DECL {
            let names: Vec<String> = member
                .children()
                .filter(|c| c.kind() == VARIABLE_DECLARATOR)
                .filter_map(|d| d.children().find(|c| c.kind() == NAME))
                .map(|n| n.text().to_string())
                .collect();
            return info.fields.iter().any(|f| names.contains(&f.name));
        }
        let name = member
            .children()
            .find(|c| c.kind() == NAME)
            .map(|n| n.text().to_string())
            .unwrap_or_default();
        let count = parameters(member).len();
        info.methods
            .iter()
            .any(|m| m.name == name && m.parameters.len() == count)
    }

    /// Imports of `to` for the classes the `members` of `from` name that `to` does not see.
    fn import_for(
        &self,
        from: &SourceFile,
        members: &[SyntaxNode],
        to: &SourceFile,
        edits: &mut Edits,
    ) {
        if from.path == to.path || members.is_empty() {
            return;
        }
        let named: HashSet<String> = members
            .iter()
            .flat_map(|m| m.descendants_with_tokens())
            .filter_map(NodeOrToken::into_token)
            .filter(|t| t.kind() == IDENT)
            .map(|t| t.text().to_string())
            .collect();
        let from_package = package_of(from);
        let to_package = package_of(to);
        let present = single_imports(to);
        let mut wanted = BTreeSet::new();
        for import in single_imports(from) {
            let (package, simple) = import.rsplit_once('.').unwrap_or(("", import.as_str()));
            if named.contains(simple) && package != to_package && !present.contains(&import) {
                wanted.insert(import.clone());
            }
        }
        if from_package != to_package {
            for name in &named {
                let binary = if from_package.is_empty() {
                    name.clone()
                } else {
                    format!("{from_package}.{name}")
                };
                if !from_package.is_empty()
                    && self.classes.class(&binary).is_some()
                    && !present.contains(&binary)
                {
                    wanted.insert(binary);
                }
            }
        }
        let wanted: Vec<String> = wanted.into_iter().collect();
        for edit in super::complete::import_edits(&to.root, &wanted) {
            edits.replace(
                to,
                TextRange::new(to_size(edit.start), to_size(edit.end)),
                edit.insert,
            );
        }
    }
}

/// The names a file imports one by one, not static, not `*`.
fn single_imports(file: &SourceFile) -> Vec<String> {
    file.root
        .children()
        .filter(|c| c.kind() == IMPORT_DECL)
        .filter(|i| {
            !i.children_with_tokens()
                .any(|e| matches!(e.kind(), STATIC_KW | STAR))
        })
        .filter_map(|i| i.children().find(|c| c.kind() == QUALIFIED_NAME))
        .map(|n| n.text().to_string().split_whitespace().collect())
        .collect()
}

/// A member's name; a method's with its parameter types, a field declaration's names.
fn member_name(member: &SyntaxNode) -> String {
    if member.kind() == FIELD_DECL {
        return member
            .children()
            .filter(|c| c.kind() == VARIABLE_DECLARATOR)
            .filter_map(|d| d.children().find(|c| c.kind() == NAME))
            .map(|n| n.text().to_string())
            .collect::<Vec<_>>()
            .join(", ");
    }
    let name = member
        .children()
        .find(|c| c.kind() == NAME)
        .map(|n| n.text().to_string())
        .unwrap_or_default();
    let types: Vec<String> = parameters(member)
        .iter()
        .map(|p| {
            let mut text = String::new();
            for element in p.children_with_tokens() {
                match element.kind() {
                    MODIFIERS => continue,
                    NAME => break,
                    _ => match &element {
                        NodeOrToken::Node(n) => text.push_str(&n.text().to_string()),
                        NodeOrToken::Token(t) => text.push_str(t.text()),
                    },
                }
            }
            text.split_whitespace().collect::<Vec<_>>().join(" ")
        })
        .collect();
    format!("{name}({})", types.join(", "))
}

fn parameters(method: &SyntaxNode) -> Vec<SyntaxNode> {
    method
        .children()
        .find(|c| c.kind() == PARAM_LIST)
        .map(|l| l.children().filter(|p| p.kind() == PARAM).collect())
        .unwrap_or_default()
}

fn has_body(method: &SyntaxNode) -> bool {
    method.children().any(|c| c.kind() == BLOCK)
}

/// Whether the modifiers of `declaration` hold the keyword `kind`.
fn has(declaration: &SyntaxNode, kind: devforge_syntax::SyntaxKind) -> bool {
    declaration
        .children()
        .find(|c| c.kind() == MODIFIERS)
        .is_some_and(|m| m.children_with_tokens().any(|e| e.kind() == kind))
}

fn annotated(declaration: &SyntaxNode, name: &str) -> bool {
    declaration
        .children()
        .find(|c| c.kind() == MODIFIERS)
        .is_some_and(|m| {
            m.children().filter(|a| a.kind() == ANNOTATION).any(|a| {
                let text = a.text().to_string();
                let text = text.trim_start_matches('@').trim();
                text == name || text.ends_with(&format!(".{name}"))
            })
        })
}

/// The spaces and tabs that start the line `node` starts on.
fn line_indent(text: &str, node: &SyntaxNode) -> String {
    let at = usize::from(node.text_range().start());
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let line = &text[start..];
    line[..line.len() - line.trim_start_matches([' ', '\t']).len()].to_string()
}

fn contains(range: TextRange, place: &Place) -> bool {
    usize::from(range.start()) <= place.start && place.end <= usize::from(range.end())
}

fn display(binary: &str) -> String {
    binary
        .rsplit('.')
        .next()
        .unwrap_or(binary)
        .replace('$', ".")
}

/// The modifier keywords of `member` written without those in `dropped`, and the rest of it:
/// its type parameters, type, name, parameters, throws and body.
fn split_modifiers(
    member: &SyntaxNode,
    dropped: &[devforge_syntax::SyntaxKind],
) -> (Vec<String>, String) {
    let mut modifiers = Vec::new();
    if let Some(list) = member.children().find(|c| c.kind() == MODIFIERS) {
        for element in list.children_with_tokens() {
            match &element {
                NodeOrToken::Node(n) if n.kind() == ANNOTATION => {
                    let text = n.text().to_string();
                    if !text.trim_start_matches('@').trim().ends_with("Override") {
                        modifiers.push(text);
                    }
                }
                NodeOrToken::Token(t) if !trivia(t.kind()) && !dropped.contains(&t.kind()) => {
                    modifiers.push(t.text().to_string());
                }
                _ => {}
            }
        }
    }
    let start = member
        .children()
        .find(|c| c.kind() == MODIFIERS)
        .map_or(member.text_range().start(), |m| m.text_range().end());
    let text = member.text().to_string();
    let offset = usize::from(start - member.text_range().start());
    (modifiers, text[offset..].trim_start().to_string())
}

/// The abstract declaration of the method `member`: in an interface without modifiers, in a
/// class `abstract` and at least protected.
fn declaration(member: &SyntaxNode, interface: bool) -> String {
    let dropped = [
        FINAL_KW,
        SYNCHRONIZED_KW,
        NATIVE_KW,
        DEFAULT_KW,
        ABSTRACT_KW,
        PRIVATE_KW,
    ];
    let (mut modifiers, rest) = split_modifiers(member, &dropped);
    let head = match member.children().find(|c| c.kind() == BLOCK) {
        Some(block) => {
            let cut = usize::from(block.text_range().start() - member.text_range().start());
            let text = member.text().to_string();
            let before_rest = text.len() - rest.len();
            text[before_rest..cut.max(before_rest)]
                .trim_end()
                .to_string()
        }
        None => rest.trim_end().trim_end_matches(';').trim_end().to_string(),
    };
    if interface {
        modifiers.retain(|m| m.starts_with('@'));
    } else {
        if has(member, PRIVATE_KW) {
            modifiers.push("protected".to_string());
        }
        modifiers.push("abstract".to_string());
    }
    let mut words = modifiers;
    words.push(head);
    format!("{};", words.join(" "))
}

/// `member` as it is written where it goes: into an interface a method becomes a default one
/// (or stays static) and loses its visibility; `protected` when it was private and is still
/// used where it was.
fn full_text(file: &SourceFile, member: &SyntaxNode, interface: bool, opened: bool) -> String {
    let text = member.text().to_string();
    let indent = line_indent(&file.text, member);
    let text = reindent(&text, &indent, "", false);
    if interface && member.kind() == METHOD_DECL {
        let dropped = [
            PUBLIC_KW,
            PROTECTED_KW,
            PRIVATE_KW,
            FINAL_KW,
            SYNCHRONIZED_KW,
            ABSTRACT_KW,
        ];
        let (mut modifiers, _) = split_modifiers(member, &dropped);
        if !has(member, STATIC_KW) {
            modifiers.insert(0, "default".to_string());
        }
        let rest_start = member
            .children()
            .find(|c| c.kind() == MODIFIERS)
            .map_or(0, |m| {
                usize::from(m.text_range().end() - member.text_range().start())
            });
        let rest = reindent(&member.text().to_string()[rest_start..], &indent, "", false);
        let mut words = modifiers;
        words.push(rest.trim_start().to_string());
        return words.join(" ");
    }
    if interface && member.kind() == FIELD_DECL {
        let dropped = [PUBLIC_KW, STATIC_KW, FINAL_KW];
        let (modifiers, rest) = split_modifiers(member, &dropped);
        let mut words = modifiers;
        words.push(rest);
        return words.join(" ");
    }
    if opened
        && let Some(private) = member
            .children()
            .find(|c| c.kind() == MODIFIERS)
            .and_then(|m| m.children_with_tokens().find(|e| e.kind() == PRIVATE_KW))
    {
        let at = usize::from(private.text_range().start() - member.text_range().start());
        let mut opened = member.text().to_string();
        opened.replace_range(at..at + "private".len(), "protected");
        return reindent(&opened, &indent, "", false);
    }
    text
}

/// The edit that gives `member` the visibility `kind` (a keyword): in place of its own, or
/// first.
fn visibility(member: &SyntaxNode, kind: devforge_syntax::SyntaxKind) -> (TextRange, String) {
    let word = if kind == PROTECTED_KW {
        "protected"
    } else {
        "public"
    };
    let current = member
        .children()
        .find(|c| c.kind() == MODIFIERS)
        .and_then(|m| {
            m.children_with_tokens()
                .find(|e| matches!(e.kind(), PUBLIC_KW | PROTECTED_KW | PRIVATE_KW))
        });
    match current {
        Some(token) => (token.text_range(), word.to_string()),
        None => {
            // After its annotations, before its other modifiers and type.
            let at = member
                .children()
                .find(|c| c.kind() == MODIFIERS)
                .and_then(|m| {
                    m.children_with_tokens()
                        .find(|e| !trivia(e.kind()) && e.kind() != ANNOTATION)
                })
                .map(|e| e.text_range().start())
                .or_else(|| {
                    member
                        .children_with_tokens()
                        .find(|e| e.kind() != MODIFIERS && !trivia(e.kind()))
                        .map(|e| e.text_range().start())
                })
                .unwrap_or(member.text_range().start());
            (TextRange::empty(at), format!("{word} "))
        }
    }
}

/// Writes `members` (each without indent) last in the body of `class` of `file`.
fn insert_members(file: &SourceFile, class: &SyntaxNode, members: &[String], edits: &mut Edits) {
    if members.is_empty() {
        return;
    }
    let Some(body) = class.children().find(|c| c.kind() == CLASS_BODY) else {
        return;
    };
    let Some(close) = body
        .children_with_tokens()
        .filter(|e| e.kind() == R_CURLY)
        .last()
    else {
        return;
    };
    let text = &file.text;
    let class_indent = line_indent(text, class);
    let unit = indent_unit(text, "");
    let indent = format!("{class_indent}{unit}");
    let close_at = usize::from(close.text_range().start());
    let line_start = text[..close_at].rfind('\n').map_or(0, |i| i + 1);
    let alone = text[line_start..close_at].trim().is_empty();
    let written: Vec<String> = members
        .iter()
        .map(|m| reindent(m, "", &indent, true))
        .collect();
    let joined = written.join("\n\n");
    let empty = body.children().next().is_none();
    let (at, insert) = if alone {
        let lead = if empty { "" } else { "\n" };
        (line_start, format!("{lead}{joined}\n"))
    } else {
        let lead = if empty { "\n" } else { "\n\n" };
        (close_at, format!("{lead}{joined}\n{class_indent}"))
    };
    edits.replace(file, TextRange::empty(to_size(at)), insert);
}

fn trivia(kind: devforge_syntax::SyntaxKind) -> bool {
    matches!(
        kind,
        WHITESPACE | LINE_COMMENT | BLOCK_COMMENT | DOC_COMMENT
    )
}

fn to_size(at: usize) -> devforge_syntax::TextSize {
    devforge_syntax::TextSize::from(u32::try_from(at).unwrap_or(u32::MAX))
}

#[cfg(test)]
#[path = "members_test.rs"]
mod tests;
