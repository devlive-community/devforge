//! Move: a file's classes to another package, or a package (its subpackages with it) to
//! another name, the code that names them updated.
//!
//! A class moved takes its file to the target package's folder of the same source root; its
//! `package` declaration changes; names written with the old package (imports, qualified
//! names) get the new one; code that used the class without naming its package gets an
//! import; and the moved file imports what it used of the package it left. A package moved
//! takes all its files (those of its subpackages too) to the folders of the new name, and
//! every name written with the old package gets the new one.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use devforge_java_resolve::ClassPath;
use devforge_java_stubs::Modifiers;
use devforge_java_syntax::kinds::{
    BLOCK_COMMENT, DOC_COMMENT, DOT, IDENT, IMPORT_DECL, LINE_COMMENT, PACKAGE_DECL, PACKAGE_KW,
    SEMICOLON, STAR, WHITESPACE,
};
use devforge_syntax::{NodeOrToken, SyntaxToken, TextRange};

use super::rename::valid;
use super::{Declared, Project, Rename, RenameConflict, RenameEdit, SourceFile, ident_at};

/// What a move at an offset moves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Moving {
    /// A file's classes (`kind` `class`, `name` the class the file is named after) or a package
    /// (`kind` `package`, `name` the package); `from` the package they are in, `packages` those
    /// of the project, to choose from.
    Subject {
        kind: &'static str,
        name: String,
        from: String,
        packages: Vec<String>,
    },
    /// Why it cannot be moved: a message key of the plugin.
    Problem(&'static str),
    Nothing,
}

/// The package a file declares; `""` for the unnamed package.
pub(super) fn package_of(file: &SourceFile) -> String {
    file.tree.package.clone().unwrap_or_default()
}

fn is_trivia(token: &SyntaxToken) -> bool {
    matches!(
        token.kind(),
        WHITESPACE | LINE_COMMENT | BLOCK_COMMENT | DOC_COMMENT
    )
}

/// The code tokens of `file`, comments and white space left out.
fn code_tokens(file: &SourceFile) -> Vec<SyntaxToken> {
    file.root
        .descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .filter(|token| !is_trivia(token))
        .collect()
}

/// The name its `package` declaration gives, from its first identifier to its last.
fn package_name(file: &SourceFile) -> Option<TextRange> {
    let declaration = file.root.children().find(|n| n.kind() == PACKAGE_DECL)?;
    let mut after = false;
    let mut range: Option<TextRange> = None;
    for token in declaration
        .descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
    {
        match token.kind() {
            PACKAGE_KW => after = true,
            SEMICOLON => break,
            IDENT if after => {
                range = Some(range.map_or(token.text_range(), |r| r.cover(token.text_range())));
            }
            _ => {}
        }
    }
    range
}

/// Where the names `segments` start a qualified name in the code of `file` (`a.b` in `a.b.C`
/// and in `import a.b.*;`): the range of each segment, wherever they are followed by a dot and
/// then by the name `then`, or by any name or `*` without one.
pub(super) fn qualified(
    file: &SourceFile,
    segments: &[&str],
    then: Option<&str>,
) -> Vec<Vec<TextRange>> {
    let tokens = code_tokens(file);
    let mut found = Vec::new();
    'starts: for start in 0..tokens.len() {
        if start > 0 && tokens[start - 1].kind() == DOT {
            continue;
        }
        let mut at = start;
        let mut ranges = Vec::new();
        for segment in segments {
            match (tokens.get(at), tokens.get(at + 1)) {
                (Some(name), Some(dot))
                    if name.kind() == IDENT && name.text() == *segment && dot.kind() == DOT =>
                {
                    ranges.push(name.text_range());
                    at += 2;
                }
                _ => continue 'starts,
            }
        }
        let next = tokens.get(at);
        let ok = match then {
            Some(name) => next.is_some_and(|t| t.kind() == IDENT && t.text() == name),
            None => next.is_some_and(|t| t.kind() == IDENT || t.kind() == STAR),
        };
        if ok && !ranges.is_empty() {
            found.push(ranges);
        }
    }
    found
}

/// The names `file` imports, as written (`a.b.C`, `a.b.*`, `static a.B.m`).
fn imports(file: &SourceFile) -> Vec<String> {
    file.root
        .children()
        .filter(|n| n.kind() == IMPORT_DECL)
        .map(|n| {
            n.descendants_with_tokens()
                .filter_map(NodeOrToken::into_token)
                .filter(|t| !is_trivia(t) && !matches!(t.kind(), SEMICOLON) && t.text() != "import")
                .map(|t| t.text().to_string())
                .collect::<Vec<_>>()
                .join("")
        })
        .collect()
}

/// Where an import is added to `file`, and the text around it: after its last import, after
/// its `package` declaration, or at its start.
fn import_place(file: &SourceFile) -> (usize, &'static str, &'static str) {
    if let Some(last) = file
        .root
        .children()
        .filter(|n| n.kind() == IMPORT_DECL)
        .last()
    {
        return (last.text_range().end().into(), "\n", "");
    }
    if let Some(package) = file.root.children().find(|n| n.kind() == PACKAGE_DECL) {
        return (package.text_range().end().into(), "\n\n", "");
    }
    (0, "", "\n\n")
}

/// The folder the packages of `file` start at: its folder without the package's folders.
fn source_root(file: &SourceFile) -> Option<PathBuf> {
    let mut folder = file.path.parent()?.to_path_buf();
    let package = package_of(file);
    for segment in package.split('.').filter(|s| !s.is_empty()).rev() {
        if folder.file_name()?.to_str()? != segment {
            return None;
        }
        folder = folder.parent()?.to_path_buf();
    }
    Some(folder)
}

fn folder_of(root: &Path, package: &str) -> PathBuf {
    package
        .split('.')
        .filter(|s| !s.is_empty())
        .fold(root.to_path_buf(), |folder, segment| folder.join(segment))
}

/// Whether `package` is a name packages can have.
fn valid_package(package: &str) -> bool {
    !package.is_empty() && package.split('.').all(|segment| valid(segment, false))
}

fn edit(file: &SourceFile, range: TextRange, text: &str) -> RenameEdit {
    let (start, end) = (usize::from(range.start()), usize::from(range.end()));
    RenameEdit {
        path: file.path.clone(),
        start,
        end,
        old: file.text[start..end].to_string(),
        text: text.to_string(),
        category: "code",
    }
}

fn conflict(
    severity: &'static str,
    key: &'static str,
    params: Vec<(&'static str, String)>,
) -> RenameConflict {
    RenameConflict {
        severity,
        key,
        params,
        at: None,
    }
}

impl Project {
    /// What a move at `offset` of `file` would move.
    pub fn prepare_move(&self, file: &SourceFile, offset: usize) -> Moving {
        self.as_of(file, |project| {
            let packages: Vec<String> = project
                .files
                .iter()
                .map(|f| package_of(f))
                .filter(|p| !p.is_empty())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            let from = package_of(file);
            if source_root(file).is_none() {
                return Moving::Problem("java.move.unknown-root");
            }
            let in_package = ident_at(&file.root, offset)
                .is_some_and(|t| t.ancestors().any(|n| n.kind() == PACKAGE_DECL));
            if in_package {
                if from.is_empty() {
                    return Moving::Nothing;
                }
                return Moving::Subject {
                    kind: "package",
                    name: from.clone(),
                    from,
                    packages,
                };
            }
            match project.moved_classes(file).first() {
                Some(name) => Moving::Subject {
                    kind: "class",
                    name: name.clone(),
                    from,
                    packages,
                },
                None => Moving::Nothing,
            }
        })
    }

    /// What moving what `prepare_move` names at `offset` of `file` to the package `target`
    /// changes. `Err` is a message key: why it cannot be done.
    pub fn move_to(
        &self,
        file: &SourceFile,
        offset: usize,
        target: &str,
    ) -> Result<Rename, &'static str> {
        let target = target.trim();
        if !valid_package(target) {
            return Err("java.move.invalid-package");
        }
        match self.prepare_move(file, offset) {
            Moving::Subject {
                kind: "package",
                from,
                ..
            } => self.as_of(file, |project| project.move_package(&from, target)),
            Moving::Subject { .. } => self.as_of(file, |project| {
                let file = project
                    .file(&file.path)
                    .cloned()
                    .ok_or("java.move.nothing")?;
                project.move_classes(&file, target)
            }),
            Moving::Problem(problem) => Err(problem),
            Moving::Nothing => Err("java.move.nothing"),
        }
    }

    /// What moving the folder `from` to `to` changes, `file` being one of the files in it:
    /// the package it holds gets the name of the new place. `None` when it holds no package of
    /// a source root (it is one, or holds some), or the package stays the same.
    pub fn move_folder(
        &self,
        file: &SourceFile,
        from: &Path,
        to: &Path,
    ) -> Result<Option<Rename>, &'static str> {
        self.as_of(file, |project| {
            let Ok(package) = project.package_in(file, from) else {
                return Ok(None);
            };
            // Into another source root, the package is what the folder is there.
            let root = project
                .files
                .iter()
                .filter_map(|f| source_root(f))
                .filter(|root| to.starts_with(root))
                .max_by_key(|root| root.components().count());
            let Some(rest) = root.as_ref().and_then(|root| to.strip_prefix(root).ok()) else {
                return Ok(None);
            };
            let target: Vec<_> = rest
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect();
            let target = target.join(".");
            if target == package || target.is_empty() {
                return Ok(None);
            }
            if !valid_package(&target) {
                return Err("java.move.invalid-package");
            }
            project.move_package(&package, &target).map(Some)
        })
    }

    /// The package whose folder is `folder`, in the source root of `file`. `Err` is a message
    /// key: the folder is not in that root, or is the root itself (the unnamed package).
    pub fn package_in(&self, file: &SourceFile, folder: &Path) -> Result<String, &'static str> {
        let root = source_root(file).ok_or("java.move.unknown-root")?;
        let rest = folder
            .strip_prefix(&root)
            .map_err(|_| "java.move.outside-sources")?;
        let segments: Vec<String> = rest
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        if segments.is_empty() {
            return Err("java.move.unnamed-target");
        }
        Ok(segments.join("."))
    }

    /// The top-level classes `file` declares, the one it is named after first.
    fn moved_classes(&self, file: &SourceFile) -> Vec<String> {
        let stem = file.stem();
        let mut names: Vec<String> = file
            .tree
            .types()
            .filter(|(_, item)| item.outer.is_none() && item.ast.is_some())
            .map(|(_, item)| item.name.clone())
            .collect();
        names.sort_by_key(|name| *name != stem);
        names
    }

    fn move_classes(&self, file: &SourceFile, target: &str) -> Result<Rename, &'static str> {
        let from = package_of(file);
        if from == target {
            return Err("java.move.same-package");
        }
        let root = source_root(file).ok_or("java.move.unknown-root")?;
        let classes = self.moved_classes(file);
        if classes.is_empty() {
            return Err("java.move.nothing");
        }
        let binary = |package: &str, class: &str| {
            if package.is_empty() {
                class.to_string()
            } else {
                format!("{package}.{class}")
            }
        };
        let mut moved = Rename::default();
        for class in &classes {
            if self.classes.class(&binary(target, class)).is_some() {
                moved.conflicts.push(conflict(
                    "error",
                    "java.move.class-exists",
                    vec![("name", binary(target, class))],
                ));
            }
        }
        // Its own package declaration.
        match package_name(file) {
            Some(range) => moved.edits.push(edit(file, range, target)),
            None => moved.edits.push(RenameEdit {
                path: file.path.clone(),
                start: 0,
                end: 0,
                old: String::new(),
                text: format!("package {target};\n\n"),
                category: "code",
            }),
        }
        for class in &classes {
            moved
                .names
                .push((binary(&from, class), binary(target, class)));
        }
        let segments: Vec<&str> = from.split('.').filter(|s| !s.is_empty()).collect();
        // The imports each file needs, by file.
        let mut wanted: BTreeMap<PathBuf, BTreeSet<String>> = BTreeMap::new();
        for class in &classes {
            // Names written with the old package.
            if !segments.is_empty() {
                for other in &self.files {
                    for ranges in qualified(other, &segments, Some(class)) {
                        let range = ranges[0].cover(ranges[ranges.len() - 1]);
                        moved.edits.push(edit(other, range, target));
                    }
                }
            }
            // Code that used it without its package: imports it, unless in the target package.
            let Some(declared) = self.class_place(&binary(&from, class)) else {
                continue;
            };
            let Some(own) = self.file(&declared.path).cloned() else {
                continue;
            };
            let mut losing_access = false;
            let public = self
                .classes
                .class(&binary(&from, class))
                .is_some_and(|info| info.modifiers.has(Modifiers::PUBLIC));
            for usage in self.usages_in(&own, declared.start) {
                if usage.path == file.path {
                    continue;
                }
                let Some(user) = self.file(&usage.path) else {
                    continue;
                };
                let package = package_of(user);
                if !public && package != target {
                    losing_access = true;
                }
                let qualified_use = user.text[..usage.start].trim_end().ends_with('.');
                let imported = imports(user).iter().any(|i| *i == binary(&from, class));
                if qualified_use || imported || package == target {
                    continue;
                }
                wanted
                    .entry(usage.path.clone())
                    .or_default()
                    .insert(binary(target, class));
            }
            if losing_access {
                moved.conflicts.push(conflict(
                    "warning",
                    "java.move.loses-access",
                    vec![("name", class.clone())],
                ));
            }
        }
        // The moved file imports what it used of the package it left.
        let own: HashSet<&str> = classes.iter().map(String::as_str).collect();
        let present = imports(file);
        let mut left_behind = BTreeSet::new();
        for token in code_tokens(file) {
            if token.kind() != IDENT || own.contains(token.text()) {
                continue;
            }
            let start = usize::from(token.text_range().start());
            if file.text[..start].trim_end().ends_with('.') {
                continue;
            }
            for place in self.declaration_in(file, start) {
                let Some(Declared::Class(binary_name)) = self.declared(&place) else {
                    continue;
                };
                let top = binary_name
                    .split('$')
                    .next()
                    .unwrap_or_default()
                    .to_string();
                let package = top.rsplit_once('.').map_or("", |(p, _)| p);
                if package == from && !present.contains(&top) && place.path != file.path {
                    left_behind.insert(top);
                }
            }
        }
        if !left_behind.is_empty() {
            if from.is_empty() {
                moved
                    .conflicts
                    .push(conflict("error", "java.move.unnamed-package", Vec::new()));
            } else {
                wanted
                    .entry(file.path.clone())
                    .or_default()
                    .extend(left_behind);
            }
        }
        for (path, names) in wanted {
            let Some(user) = self.file(&path) else {
                continue;
            };
            let (at, before, after) = import_place(user);
            let lines: Vec<String> = names.iter().map(|name| format!("import {name};")).collect();
            moved.edits.push(RenameEdit {
                path,
                start: at,
                end: at,
                old: String::new(),
                text: format!("{before}{}{after}", lines.join("\n")),
                category: "code",
            });
        }
        let name = file.path.file_name().ok_or("java.move.nothing")?;
        moved
            .moved
            .push((file.path.clone(), folder_of(&root, target).join(name)));
        moved
            .edits
            .sort_by(|a, b| (&a.path, a.start).cmp(&(&b.path, b.start)));
        Ok(moved)
    }

    /// Moves package `from` (with its subpackages) to `target`.
    pub(super) fn move_package(&self, from: &str, target: &str) -> Result<Rename, &'static str> {
        if from == target {
            return Err("java.move.same-package");
        }
        if target.starts_with(&format!("{from}.")) {
            return Err("java.move.into-itself");
        }
        let segments: Vec<&str> = from.split('.').collect();
        let mut moved = Rename {
            names: vec![(from.to_string(), target.to_string())],
            ..Rename::default()
        };
        let mut folders = BTreeMap::new();
        let inside = |package: &str| package == from || package.starts_with(&format!("{from}."));
        if self.files.iter().any(|f| package_of(f) == target) {
            moved.conflicts.push(conflict(
                "warning",
                "java.move.package-exists",
                vec![("name", target.to_string())],
            ));
        }
        for file in &self.files {
            let package = package_of(file);
            if inside(&package) {
                let root = source_root(file).ok_or("java.move.unknown-root")?;
                let rest = &package[from.len()..];
                let name = file.path.file_name().ok_or("java.move.nothing")?;
                let to = folder_of(&root, &format!("{target}{rest}")).join(name);
                moved.moved.push((file.path.clone(), to));
                folders.insert(folder_of(&root, from), folder_of(&root, target));
                if package == from
                    && let Some(range) = package_name(file)
                {
                    moved.edits.push(edit(file, range, target));
                }
            }
            for ranges in qualified(file, &segments, None) {
                let range = ranges[0].cover(ranges[ranges.len() - 1]);
                moved.edits.push(edit(file, range, target));
            }
        }
        moved.folders = folders.into_iter().collect();
        moved
            .edits
            .sort_by(|a, b| (&a.path, a.start).cmp(&(&b.path, b.start)));
        Ok(moved)
    }
}

#[cfg(test)]
#[path = "moving_test.rs"]
mod tests;
