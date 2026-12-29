//! Rename: a class, a method, a field, a variable or a type parameter of the project's sources,
//! everywhere it is used.
//!
//! What is renamed is what the name at the offset declares or stands for. A method is renamed
//! with the methods it overrides and those that override it (one name for all of them); a
//! class with its constructors, and its file when it is the class the file is named after.
//! What would clash with the new name is a conflict; mentions of the old name in comments and
//! strings can be renamed too, marked as such so they can be left out.

use std::collections::HashSet;
use std::path::PathBuf;

use devforge_java_hir::{Body, Pat};
use devforge_java_stubs::{MethodStub, Modifiers, TypeRef};
use devforge_java_syntax::kinds::{
    self, BLOCK_COMMENT, DOC_COMMENT, LINE_COMMENT, PACKAGE_DECL, STRING_LITERAL, TEXT_BLOCK,
};
use devforge_syntax::NodeOrToken;

use devforge_java_resolve::ClassPath;

use super::{Declared, Place, Project, SourceFile, ident_at, is_body_owner, place, unique};

/// The name at an offset that can be renamed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameTarget {
    /// The name's bytes in the file asked about.
    pub start: usize,
    pub end: usize,
    pub name: String,
    /// Whether mentions of it in comments and strings are worth offering: it is a class or a
    /// member, whose name is seen outside its code.
    pub text_occurrences: bool,
}

/// What a rename at an offset can do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Renaming {
    Target(RenameTarget),
    /// Why it cannot: a message key of the plugin.
    Problem(&'static str),
    /// No name, or one nothing is known about.
    Nothing,
}

/// One replacement of the old name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameEdit {
    pub path: PathBuf,
    pub start: usize,
    pub end: usize,
    /// The text replaced: the old name.
    pub old: String,
    /// What replaces it.
    pub text: String,
    /// `code`, `comment` or `string`.
    pub category: &'static str,
}

/// What the new name would clash with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameConflict {
    /// `error` or `warning`.
    pub severity: &'static str,
    /// A message key of the plugin.
    pub key: &'static str,
    pub params: Vec<(&'static str, String)>,
    pub at: Option<Place>,
}

/// What renaming changes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Rename {
    /// Ordered by file, then by offset.
    pub edits: Vec<RenameEdit>,
    /// Files moved, each with its new path: the file named after a renamed class, the files of
    /// a package.
    pub moved: Vec<(PathBuf, PathBuf)>,
    /// The folders of a package moved, one in each source root that has it, each with its new
    /// path: what is in them beside Java goes along where the new one is not there yet.
    pub folders: Vec<(PathBuf, PathBuf)>,
    /// The full names that change, each with the new one: files that are not Java write them
    /// too (`a.b.C` in a configuration).
    pub names: Vec<(String, String)>,
    /// Files deleted: the file of a class deleted with nothing else in it.
    pub deleted: Vec<PathBuf>,
    pub conflicts: Vec<RenameConflict>,
}

/// What kind of declaration is renamed.
#[derive(Debug, Clone)]
pub(super) enum Renamed {
    Class(String),
    Method(String, usize),
    Field(String),
    /// A variable, a parameter or a type parameter.
    Local,
    /// The package whose name ends with the segment renamed, by its whole name.
    Package(String),
}

/// Words Java keeps for itself, which no name may be.
pub(super) const RESERVED: &[&str] = &["true", "false", "null", "_"];
/// Words that may name a variable or a method but not a type.
const NOT_TYPES: &[&str] = &["var", "yield", "record", "sealed", "permits"];

/// Whether `name` can be what is renamed: a Java identifier that is no keyword.
pub(super) fn valid(name: &str, class: bool) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    let part = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    (first.is_alphabetic() || first == '_' || first == '$')
        && chars.all(part)
        && kinds::keyword(name).is_none()
        && !RESERVED.contains(&name)
        && !(class && NOT_TYPES.contains(&name))
}

impl Project {
    /// What can be renamed at `offset` (bytes) of `file`, which may be newer than the
    /// project's copy of it.
    pub fn prepare_rename(&self, file: &SourceFile, offset: usize) -> Renaming {
        self.as_of(file, |project| {
            let Some(token) = ident_at(&file.root, offset) else {
                return Renaming::Nothing;
            };
            let range = token.text_range();
            match project.renamed(file, offset) {
                Ok(Some((renamed, _))) => Renaming::Target(RenameTarget {
                    start: range.start().into(),
                    end: range.end().into(),
                    name: token.text().to_string(),
                    text_occurrences: !matches!(renamed, Renamed::Local | Renamed::Package(_)),
                }),
                Ok(None) => Renaming::Nothing,
                Err(problem) => Renaming::Problem(problem),
            }
        })
    }

    /// What renaming the name at `offset` of `file` to `new_name` changes, mentions in comments
    /// and strings too with `text_occurrences`. `Err` is a message key: why it cannot be done.
    pub fn rename(
        &self,
        file: &SourceFile,
        offset: usize,
        new_name: &str,
        text_occurrences: bool,
    ) -> Result<Rename, &'static str> {
        self.as_of(file, |project| {
            let (renamed, declaration) = project
                .renamed(file, offset)?
                .ok_or("java.rename.nothing")?;
            if !valid(new_name, matches!(renamed, Renamed::Class(_))) {
                return Err("java.rename.invalid-name");
            }
            let old = ident_at(&file.root, offset)
                .map(|t| t.text().to_string())
                .ok_or("java.rename.nothing")?;
            if old == new_name {
                return Ok(Rename::default());
            }
            if let Renamed::Package(package) = &renamed {
                let target = match package.rsplit_once('.') {
                    Some((parent, _)) => format!("{parent}.{new_name}"),
                    None => new_name.to_string(),
                };
                return project.move_package(package, &target);
            }
            project.renaming(&renamed, &declaration, &old, new_name, text_occurrences)
        })
    }

    /// What the name at `offset` declares or stands for, and the place of its declaration;
    /// `Err` when it is not the sources' to rename.
    pub(super) fn renamed(
        &self,
        file: &SourceFile,
        offset: usize,
    ) -> Result<Option<(Renamed, Place)>, &'static str> {
        let Some(token) = ident_at(&file.root, offset) else {
            return Ok(None);
        };
        let own = place(file, token.text_range());
        // A segment of the package a file declares: that package, up to the segment.
        if token.ancestors().any(|n| n.kind() == PACKAGE_DECL) {
            let package = super::moving::package_of(file);
            let segments: Vec<&str> = package.split('.').collect();
            let at = token.text_range().start();
            let before = token
                .ancestors()
                .find(|n| n.kind() == PACKAGE_DECL)
                .into_iter()
                .flat_map(|d| d.descendants_with_tokens())
                .filter_map(NodeOrToken::into_token)
                .skip_while(|t| t.kind() != kinds::PACKAGE_KW)
                .filter(|t| t.kind() == kinds::IDENT && t.text_range().start() < at)
                .count();
            let prefix = segments[..(before + 1).min(segments.len())].join(".");
            let declaration = own.ok_or("java.rename.nothing")?;
            return Ok(Some((Renamed::Package(prefix), declaration)));
        }
        let declaration = match own.as_ref().filter(|own| self.declared(own).is_some()) {
            Some(own) => own.clone(),
            None => {
                let found = self.declaration_in(file, offset);
                // A library's, the JDK's, or nothing known: not the sources' to rename.
                let first = found
                    .first()
                    .filter(|first| self.file(&first.path).is_some())
                    .ok_or("java.rename.not-in-sources")?;
                first.clone()
            }
        };
        let renamed = match self.declared(&declaration) {
            Some(Declared::Class(binary)) => Renamed::Class(binary),
            Some(Declared::Method(owner, at)) => {
                let method = self.method(&owner, at).ok_or("java.rename.nothing")?;
                if method.modifiers.has(Modifiers::CONSTRUCTOR) {
                    // A constructor is named after its class: renaming it renames the class.
                    let class = self.class_place(&owner).ok_or("java.rename.nothing")?;
                    return Ok(Some((Renamed::Class(owner), class)));
                }
                Renamed::Method(owner, at)
            }
            Some(Declared::Typed(..)) => match self.field_at(&declaration) {
                Some(owner) => Renamed::Field(owner),
                None => Renamed::Local,
            },
            Some(Declared::TypeParameter) => Renamed::Local,
            None => return Ok(None),
        };
        Ok(Some((renamed, declaration)))
    }

    /// The class whose field is declared at `at`, if it is a field.
    fn field_at(&self, at: &Place) -> Option<String> {
        let file = self.file(&at.path)?;
        let scope = devforge_java_resolve::FileScope::new(&file.tree, &self.classes);
        file.tree.types().find_map(|(id, item)| {
            let binary = scope.binary_name(id);
            let names = item
                .fields
                .iter()
                .map(|&f| &file.tree[f].name)
                .chain(item.components.iter().map(|&c| &file.tree[c].name));
            for name in names {
                if self.field_place(&binary, name).as_ref() == Some(at) {
                    return Some(binary.clone());
                }
            }
            None
        })
    }

    pub(super) fn renaming(
        &self,
        renamed: &Renamed,
        declaration: &Place,
        old: &str,
        new_name: &str,
        text_occurrences: bool,
    ) -> Result<Rename, &'static str> {
        let mut rename = Rename::default();
        // The declarations that take the new name, each with its usages.
        let mut declarations = vec![declaration.clone()];
        match renamed {
            Renamed::Class(binary) => {
                declarations.extend(self.constructors(binary));
                let renamed_binary = replace_last(binary, new_name);
                rename.names.push((binary.clone(), renamed_binary.clone()));
                if binary.contains('$') {
                    rename
                        .names
                        .push((display(binary), display(&renamed_binary)));
                }
                if self.classes.class(&renamed_binary).is_some() {
                    rename.conflicts.push(error(
                        "java.rename.class-exists",
                        vec![("name", display(&renamed_binary))],
                        self.class_place(&renamed_binary),
                    ));
                }
                if !binary.contains('$')
                    && self
                        .file(&declaration.path)
                        .is_some_and(|f| f.stem() == old)
                {
                    let to = declaration.path.with_file_name(format!("{new_name}.java"));
                    rename.moved.push((declaration.path.clone(), to));
                }
            }
            Renamed::Method(owner, at) => {
                let family = self.method_family(owner, *at)?;
                for (owner, method) in &family {
                    let clash = self.classes.class(owner).is_some_and(|info| {
                        info.methods.iter().any(|other| {
                            other.name == new_name
                                && other.parameters.len() == method.parameters.len()
                                && other
                                    .parameters
                                    .iter()
                                    .zip(&method.parameters)
                                    .all(|(a, b)| self.same_parameter(&a.ty, &b.ty))
                        })
                    });
                    if clash {
                        rename.conflicts.push(error(
                            "java.rename.method-exists",
                            vec![("class", display(owner)), ("name", new_name.to_string())],
                            None,
                        ));
                    }
                    declarations.extend(self.method_place(owner, method));
                }
            }
            Renamed::Field(owner) => {
                let clash = self
                    .classes
                    .class(owner)
                    .is_some_and(|info| info.fields.iter().any(|f| f.name == new_name));
                if clash {
                    rename.conflicts.push(error(
                        "java.rename.field-exists",
                        vec![("class", display(owner)), ("name", new_name.to_string())],
                        self.field_place(owner, new_name),
                    ));
                }
            }
            Renamed::Package(_) => {}
            Renamed::Local => {
                if self.binds_in_scope(declaration, new_name) {
                    rename.conflicts.push(error(
                        "java.rename.variable-exists",
                        vec![("name", new_name.to_string())],
                        None,
                    ));
                }
            }
        }
        let mut places = Vec::new();
        for declared in unique(declarations) {
            let Some(file) = self.file(&declared.path).cloned() else {
                continue;
            };
            places.extend(self.usages_in(&file, declared.start));
            places.push(declared);
        }
        let mut seen = HashSet::new();
        for place in places {
            // Only the old name itself: a usage found by its declaration has the same text.
            let text = self
                .file(&place.path)
                .and_then(|f| f.text.get(place.start..place.end));
            if text == Some(old) && seen.insert((place.path.clone(), place.start)) {
                rename.edits.push(RenameEdit {
                    path: place.path,
                    start: place.start,
                    end: place.end,
                    old: old.to_string(),
                    text: new_name.to_string(),
                    category: "code",
                });
            }
        }
        if text_occurrences && !matches!(renamed, Renamed::Local) {
            self.mentions(old, new_name, &mut seen, &mut rename.edits);
        }
        rename
            .edits
            .sort_by(|a, b| (&a.path, a.start).cmp(&(&b.path, b.start)));
        Ok(rename)
    }

    /// The constructors of the class `binary` of the sources.
    fn constructors(&self, binary: &str) -> Vec<Place> {
        let Some(info) = self.classes.class(binary) else {
            return Vec::new();
        };
        info.methods
            .iter()
            .filter(|m| m.modifiers.has(Modifiers::CONSTRUCTOR))
            .filter_map(|m| self.method_place(binary, m))
            .collect()
    }

    /// Method `at` of `owner` with the methods of the sources it overrides and those that
    /// override any of them: what must keep one name. `Err` when one it overrides is not the
    /// sources' (a library's or the JDK's).
    pub(super) fn method_family(
        &self,
        owner: &str,
        at: usize,
    ) -> Result<Vec<(String, MethodStub)>, &'static str> {
        let base = self.method(owner, at).ok_or("java.rename.nothing")?;
        let fixed = Modifiers::STATIC | Modifiers::PRIVATE;
        let mut family = vec![(owner.to_string(), base.clone())];
        if base.modifiers.0 & fixed != 0 {
            return Ok(family);
        }
        // Up: what it overrides.
        let mut queue = vec![owner.to_string()];
        let mut seen = HashSet::from([owner.to_string()]);
        while let Some(class) = queue.pop() {
            let Some(info) = self.classes.class(&class) else {
                continue;
            };
            for supertype in info.superclass.iter().chain(&info.interfaces) {
                let TypeRef::Class(supertype) = supertype else {
                    continue;
                };
                if !seen.insert(supertype.name.clone()) {
                    continue;
                }
                let Some(super_info) = self.classes.class(&supertype.name) else {
                    continue;
                };
                let overridden = super_info
                    .methods
                    .iter()
                    .find(|m| m.modifiers.0 & Modifiers::PRIVATE == 0 && self.overrides(&base, m));
                if overridden.is_some() && !self.declared.contains_key(&supertype.name) {
                    return Err("java.rename.overrides-library");
                }
                if let Some(method) = overridden {
                    family.push((supertype.name.clone(), method.clone()));
                }
                queue.push(supertype.name.clone());
            }
        }
        // Down: what overrides any of them.
        let tops = family.clone();
        for (class, method) in &tops {
            for sub in self.subtypes(class) {
                let Some(info) = self.classes.class(&sub) else {
                    continue;
                };
                for candidate in &info.methods {
                    if self.overrides(candidate, method) {
                        family.push((sub.clone(), candidate.clone()));
                    }
                }
            }
        }
        let mut seen = HashSet::new();
        family.retain(|(class, method)| seen.insert((class.clone(), method.clone())));
        Ok(family)
    }

    /// Whether a variable named `name` is declared where the variable declared at `at` is: in
    /// the same method, constructor or initializer.
    fn binds_in_scope(&self, at: &Place, name: &str) -> bool {
        let Some(file) = self.file(&at.path) else {
            return false;
        };
        let Some(token) = ident_at(&file.root, at.start) else {
            return false;
        };
        let Some(owner) = token.ancestors().find(is_body_owner) else {
            return false;
        };
        let (body, _) = Body::lower(&owner);
        body.pats()
            .any(|(_, pat)| matches!(pat, Pat::Bind { name: Some(bound), .. } if bound == name))
    }

    /// Mentions of `word` in the comments and strings of the sources not in `seen`, added to
    /// `edits`.
    fn mentions(
        &self,
        word: &str,
        new_name: &str,
        seen: &mut HashSet<(PathBuf, usize)>,
        edits: &mut Vec<RenameEdit>,
    ) {
        for file in &self.files {
            if !file.text.contains(word) {
                continue;
            }
            for element in file.root.descendants_with_tokens() {
                let NodeOrToken::Token(token) = element else {
                    continue;
                };
                let category = match token.kind() {
                    LINE_COMMENT | BLOCK_COMMENT | DOC_COMMENT => "comment",
                    STRING_LITERAL | TEXT_BLOCK => "string",
                    _ => continue,
                };
                let base = usize::from(token.text_range().start());
                for at in word_starts(token.text(), word) {
                    let start = base + at;
                    if seen.insert((file.path.clone(), start)) {
                        edits.push(RenameEdit {
                            path: file.path.clone(),
                            start,
                            end: start + word.len(),
                            old: word.to_string(),
                            text: new_name.to_string(),
                            category,
                        });
                    }
                }
            }
        }
    }
}

/// Where `word` starts in `text` with no identifier character on either side.
fn word_starts(text: &str, word: &str) -> Vec<usize> {
    let part = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '$');
    text.match_indices(word)
        .filter(|(at, _)| {
            !part(text[..*at].chars().next_back()) && !part(text[at + word.len()..].chars().next())
        })
        .map(|(at, _)| at)
        .collect()
}

/// `binary` with its last name (after the package or the outer class) replaced.
fn replace_last(binary: &str, name: &str) -> String {
    match binary.rfind(['.', '$']) {
        Some(at) => format!("{}{name}", &binary[..=at]),
        None => name.to_string(),
    }
}

/// A binary name as Java code writes it.
fn display(binary: &str) -> String {
    binary.replace('$', ".")
}

fn error(
    key: &'static str,
    params: Vec<(&'static str, String)>,
    at: Option<Place>,
) -> RenameConflict {
    RenameConflict {
        severity: "error",
        key,
        params,
        at,
    }
}

#[cfg(test)]
#[path = "rename_test.rs"]
mod tests;
