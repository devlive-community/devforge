//! The semantic errors of a file that need no inference, and the warnings that go with them:
//! types that do not exist, imports of what does not exist, and imports nothing uses, with
//! the flow errors of its bodies (see `flow.rs`).
//!
//! An error stands for one javac reports too, and none is given where javac would accept the
//! file, so what the project does not know (no JDK, say) gives nothing rather than guesses.

use std::collections::{BTreeMap, HashSet};

use devforge_java_resolve::{ClassPath, Resolution};
use devforge_java_syntax::kinds::{
    ANNOTATION, ANNOTATION_TYPE_DECL, BLOCK_COMMENT, CLASS_DECL, CLASS_TYPE, DOC_COMMENT,
    ENUM_DECL, IDENT, IMPORT_DECL, INTERFACE_DECL, LINE_COMMENT, NAME, QUALIFIED_NAME, RECORD_DECL,
    STAR, STATIC_KW, TYPE_PARAM,
};
use devforge_syntax::{NodeOrToken, SyntaxNode, TextRange};

use super::{Project, Reader, SourceFile, qualified_type_name};
use crate::Diagnostic;

impl Project {
    /// The semantic errors and warnings of `file`, which may be newer than the project's copy
    /// of it or not in the project yet; in the order of the text.
    pub fn semantic_diagnostics(&self, file: &SourceFile) -> Vec<Diagnostic> {
        if is_module_info(file) {
            return Vec::new();
        }
        let mut found = file.flow_diagnostics();
        found.extend(super::unused::unused_declarations(file));
        // Without the JDK every name of it would look unknown.
        if self.classes.has_class("java.lang.Object") {
            found.extend(self.as_of(file, |project| {
                let mut all = Check::new(project, file).all();
                all.extend(project.probable_bugs(file));
                all
            }));
        }
        found.sort_by(|a, b| (a.start, a.end, a.key).cmp(&(b.start, b.end, b.key)));
        found.dedup();
        found
    }
}

fn is_module_info(file: &SourceFile) -> bool {
    file.path
        .file_name()
        .is_some_and(|name| name == "module-info.java")
}

struct Check<'a> {
    reader: Reader<'a>,
    file: &'a SourceFile,
    found: Vec<Diagnostic>,
    /// The names local types declare (in a method, they are not among the file's items): the
    /// types and their type parameters, taken as known wherever they are written.
    local: HashSet<String>,
}

impl<'a> Check<'a> {
    fn new(project: &'a Project, file: &'a SourceFile) -> Self {
        let reader = Reader::new(project, file);
        let mut local = HashSet::new();
        for decl in file.root.descendants().filter(|n| {
            matches!(
                n.kind(),
                CLASS_DECL | INTERFACE_DECL | ENUM_DECL | RECORD_DECL | ANNOTATION_TYPE_DECL
            ) && !reader.types.contains_key(&(n.kind(), n.text_range()))
        }) {
            let declared = decl.children().filter(|c| c.kind() == NAME).chain(
                decl.descendants()
                    .filter(|n| n.kind() == TYPE_PARAM)
                    .filter_map(|p| p.children().find(|c| c.kind() == NAME)),
            );
            local.extend(declared.map(|n| n.text().to_string().trim().to_string()));
        }
        Self {
            reader,
            file,
            found: Vec::new(),
            local,
        }
    }

    fn report(&mut self, range: TextRange, severity: &'static str, key: &'static str, name: &str) {
        let mut params = BTreeMap::new();
        params.insert("name", name.to_string());
        self.found.push(Diagnostic {
            start: range.start().raw(),
            end: range.end().raw(),
            severity,
            key,
            params,
        });
    }

    fn all(mut self) -> Vec<Diagnostic> {
        let root = self.file.root.clone();
        for node in root.descendants() {
            match node.kind() {
                // The whole of a qualified type: its inner parts are packages or outer types.
                CLASS_TYPE if node.parent().is_none_or(|p| p.kind() != CLASS_TYPE) => {
                    self.class_type(&node);
                }
                IMPORT_DECL => self.import(&node),
                _ => {}
            }
        }
        self.unused_imports(&root);
        self.found
            .sort_by(|a, b| (a.start, a.end, a.key).cmp(&(b.start, b.end, b.key)));
        self.found.dedup();
        self.found
    }

    /// A type as written: an error when nothing by that name is seen there.
    fn class_type(&mut self, node: &SyntaxNode) {
        let written = qualified_type_name(node);
        let first = written.split('.').next().unwrap_or_default();
        // `var` lets the compiler infer a variable's type; no class may take that name.
        if written.is_empty()
            || written == "var"
            || self.local.contains(first)
            || self.reader.resolve_name(&written, node) != Resolution::NotFound
        {
            return;
        }
        // A member type of a class of the sources an annotation processor may add to
        // (Lombok's builders): not known to be missing.
        if let Some((outer, _)) = written.split_once('.')
            && self.processed_source_class(outer, node)
        {
            return;
        }
        let parts = names(node);
        let (Some(first), Some(last)) = (parts.first(), parts.last()) else {
            return;
        };
        let range = first.text_range().cover(last.text_range());
        self.report(range, "error", "java.check.unknown-type", &written);
    }

    /// Whether `name` at `node` is a class of the sources that carries annotations.
    fn processed_source_class(&self, name: &str, node: &SyntaxNode) -> bool {
        let Resolution::Class(binary) = self.reader.resolve_name(name, node) else {
            return false;
        };
        let Some(&(file, id)) = self.reader.project.declared.get(&binary) else {
            return false;
        };
        let file = &self.reader.project.files[file];
        file.tree[id]
            .ast
            .and_then(|ast| file.map.get(ast))
            .and_then(|(kind, range)| {
                file.root
                    .descendants()
                    .find(|n| n.kind() == kind && n.text_range() == range)
            })
            .is_some_and(|decl| {
                decl.descendants()
                    .take_while(|n| n.text_range().start() < decl.text_range().end())
                    .any(|n| n.kind() == ANNOTATION)
            })
    }

    /// An import of a class, package or member that does not exist.
    fn import(&mut self, decl: &SyntaxNode) {
        let Some(qualified) = decl.children().find(|c| c.kind() == QUALIFIED_NAME) else {
            return;
        };
        let segments = names(&qualified);
        if segments.is_empty() {
            return;
        }
        let texts: Vec<String> = segments
            .iter()
            .map(|n| n.text().to_string().trim().to_string())
            .collect();
        let is_static = has_token(decl, STATIC_KW);
        let on_demand = has_token(decl, STAR);
        let classes = &self.reader.project.classes;
        let scope = &self.reader.scope;
        // The longest leading part that is a class, and the longest that is a package.
        let class_at = (1..=texts.len())
            .rev()
            .find(|&n| scope.canonical(&texts[..n].join(".")).is_some());
        let package_at = (1..=texts.len())
            .rev()
            .find(|&n| classes.has_package(&texts[..n].join(".")));
        let whole = texts.len();
        let named = texts.join(".");
        let missing = match (is_static, on_demand) {
            // `import p.C;` or `import p.C.Inner;`: the whole is a class.
            (false, false) => class_at != Some(whole),
            // `import p.*;` or `import p.C.*;`: a package or a class.
            (false, true) => class_at != Some(whole) && package_at != Some(whole),
            // `import static p.C.m;`: the class before the member.
            (true, false) => whole < 2 || class_at.is_none_or(|n| n < whole - 1),
            // `import static p.C.*;`: a class.
            (true, true) => class_at != Some(whole),
        };
        if !missing {
            return;
        }
        // Where the name goes wrong: the first segment past what is known.
        let at = class_at.max(package_at).unwrap_or(0).min(whole - 1);
        let range = segments[at].text_range();
        // What the name says is a package: all of it for `p.*`, else all but the class (and
        // the member of a static import).
        let package_len = match (is_static, on_demand) {
            (false, true) => whole,
            (false, false) | (true, true) => whole - 1,
            (true, false) => whole.saturating_sub(2),
        };
        if class_at.is_none() && package_len > 0 && package_at.is_none_or(|n| n < package_len) {
            let package = texts[..package_len].join(".");
            self.report(range, "error", "java.check.unknown-package", &package);
        } else {
            self.report(range, "error", "java.check.unknown-type", &named);
        }
    }

    /// Single imports whose name the file never uses again: warnings.
    fn unused_imports(&mut self, root: &SyntaxNode) {
        // Every name written outside the imports, and the words of comments ({@link C}).
        let mut used: HashSet<String> = HashSet::new();
        for element in root.descendants_with_tokens() {
            let NodeOrToken::Token(token) = element else {
                continue;
            };
            match token.kind() {
                IDENT if !token.parent().ancestors().any(|n| n.kind() == IMPORT_DECL) => {
                    used.insert(token.text().to_string());
                }
                LINE_COMMENT | BLOCK_COMMENT | DOC_COMMENT => used.extend(
                    token
                        .text()
                        .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
                        .filter(|w| !w.is_empty())
                        .map(str::to_string),
                ),
                _ => {}
            }
        }
        let imports: Vec<SyntaxNode> = root
            .descendants()
            .filter(|n| n.kind() == IMPORT_DECL)
            .collect();
        for decl in imports {
            if has_token(&decl, STAR) {
                continue;
            }
            let Some(qualified) = decl.children().find(|c| c.kind() == QUALIFIED_NAME) else {
                continue;
            };
            let Some(last) = names(&qualified).pop() else {
                continue;
            };
            let name = last.text().to_string().trim().to_string();
            // One already wrong is not unused as well.
            let wrong = self
                .found
                .iter()
                .any(|d| decl.text_range().contains(d.start.into()));
            if used.contains(&name) || wrong {
                continue;
            }
            let Some(range) = crate::trimmed(&decl) else {
                continue;
            };
            let named = names(&qualified)
                .iter()
                .map(|n| n.text().to_string().trim().to_string())
                .collect::<Vec<_>>()
                .join(".");
            self.report(range, "warning", "java.check.unused-import", &named);
        }
    }
}

/// The `NAME` children of a qualified name or type, outermost first.
fn names(node: &SyntaxNode) -> Vec<SyntaxNode> {
    match node.kind() {
        CLASS_TYPE => {
            let mut found = Vec::new();
            let mut at = Some(node.clone());
            while let Some(ty) = at {
                if let Some(name) = ty.children().find(|c| c.kind() == NAME) {
                    found.push(name);
                }
                at = ty.children().find(|c| c.kind() == CLASS_TYPE);
            }
            found.reverse();
            found
        }
        _ => node.children().filter(|c| c.kind() == NAME).collect(),
    }
}

fn has_token(node: &SyntaxNode, kind: devforge_syntax::SyntaxKind) -> bool {
    node.children_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .any(|t| t.kind() == kind)
}

#[cfg(test)]
#[path = "check_test.rs"]
mod tests;
