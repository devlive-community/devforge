//! Quick fixes: what the problems at an offset can be fixed with, each a change of the project
//! like a refactoring's.
//!
//! The problems are the file's semantic diagnostics that cover the offset, or when none does,
//! those on its line. A fix is named by an id that says what it does (`import:java.util.List`),
//! so applying one finds it again among the fixes of the same place.

use devforge_java_resolve::ClassPath;
use devforge_java_stubs::Modifiers;
use devforge_java_syntax::kinds::{
    ARRAY_ACCESS, ASSIGN_EXPR, BINARY_EXPR, CONSTRUCTOR_CALL, EXPR_STMT, FIELD_ACCESS, FIELD_DECL,
    IMPORT_DECL, LITERAL, LOCAL_VAR_DECL, METHOD_CALL, METHOD_DECL, NAME_EXPR, NEW_EXPR,
    PAREN_EXPR, POSTFIX_EXPR, PREFIX_EXPR, THIS_EXPR, VARIABLE_DECLARATOR,
};
use devforge_syntax::{NodeOrToken, SyntaxNode, TextRange, TextSize};

use super::bugs;
use super::inline::Edits;
use super::unused::{self, suppress_warnings};
use super::{Project, Rename, SourceFile, complete, ident_at};
use crate::Diagnostic;

/// How many classes to offer to import for one name.
const IMPORTABLE: usize = 12;

/// A fix the user can choose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickFix {
    /// What the fix does; given back to apply it.
    pub id: String,
    /// A message key of the plugin.
    pub title: &'static str,
    pub params: Vec<(&'static str, String)>,
}

/// What a fix does.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Fix {
    /// Imports the class (binary name).
    Import(String),
    /// Removes the import declaration covering the range.
    RemoveImport(TextRange),
    /// Removes every import the file does not use.
    RemoveUnusedImports,
    /// Removes the unused declaration whose name starts there.
    RemoveDeclaration(TextSize),
    /// Keeps the declaration whose name starts there from being warned about as unused.
    SuppressUnused(TextSize),
    /// Compares the strings of the `==` or `!=` there with `equals`.
    UseEquals(TextRange),
    /// Removes the statement that assigns a variable to itself there.
    RemoveSelfAssignment(TextRange),
}

impl Project {
    /// The fixes for the problems at `offset` (bytes) of `file`, in the order to offer them.
    pub fn quick_fixes(&self, file: &SourceFile, offset: usize) -> Vec<QuickFix> {
        self.as_of(file, |project| {
            project
                .fixes_at(file, offset)
                .into_iter()
                .map(|(fix, _)| fix)
                .collect()
        })
    }

    /// The edits of the fix `id` for the problems at `offset`, with its title.
    pub fn quick_fix(
        &self,
        file: &SourceFile,
        offset: usize,
        id: &str,
    ) -> Result<(QuickFix, Rename), &'static str> {
        self.as_of(file, |project| {
            let (fix, what) = project
                .fixes_at(file, offset)
                .into_iter()
                .find(|(fix, _)| fix.id == id)
                .ok_or("java.fix.gone")?;
            let edits = project.apply(file, &what)?;
            Ok((fix, edits))
        })
    }

    /// The problems a fix at `offset` is for: those covering it, else those on its line.
    fn problems_at(&self, file: &SourceFile, offset: usize) -> Vec<Diagnostic> {
        let all = self.semantic_diagnostics(file);
        let covering: Vec<Diagnostic> = all
            .iter()
            .filter(|d| d.start as usize <= offset && offset <= d.end as usize)
            .cloned()
            .collect();
        if !covering.is_empty() {
            return covering;
        }
        let text = &file.text;
        let offset = offset.min(text.len());
        let line_start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
        let line_end = text[offset..].find('\n').map_or(text.len(), |i| offset + i);
        all.into_iter()
            .filter(|d| line_start <= d.start as usize && d.start as usize <= line_end)
            .collect()
    }

    fn fixes_at(&self, file: &SourceFile, offset: usize) -> Vec<(QuickFix, Fix)> {
        let mut found: Vec<(QuickFix, Fix)> = Vec::new();
        let mut add = |fix: Fix, title: &'static str, params: Vec<(&'static str, String)>| {
            let id = match &fix {
                Fix::Import(binary) => format!("import:{binary}"),
                Fix::RemoveImport(range) => {
                    format!("removeImport:{}", range.start().raw())
                }
                Fix::RemoveUnusedImports => "removeUnusedImports".to_string(),
                Fix::RemoveDeclaration(at) => format!("remove:{}", at.raw()),
                Fix::SuppressUnused(at) => format!("suppressUnused:{}", at.raw()),
                Fix::UseEquals(range) => format!("equals:{}", range.start().raw()),
                Fix::RemoveSelfAssignment(range) => {
                    format!("removeAssignment:{}", range.start().raw())
                }
            };
            if !found.iter().any(|(known, _)| known.id == id) {
                found.push((QuickFix { id, title, params }, fix));
            }
        };
        let problems = self.problems_at(file, offset);
        for problem in &problems {
            let range = TextRange::new(to_size(problem.start), to_size(problem.end));
            let in_import = import_at(&file.root, range).is_some();
            match problem.key {
                "java.check.unknown-type" if !in_import => {
                    let written = problem.params.get("name").cloned().unwrap_or_default();
                    for binary in self.importable(file, &written) {
                        let name = binary.replace('$', ".");
                        add(Fix::Import(binary), "java.fix.import", vec![("name", name)]);
                    }
                }
                "java.check.unknown-type" | "java.check.unknown-package" => {
                    add(
                        Fix::RemoveImport(range),
                        "java.fix.removeImport",
                        Vec::new(),
                    );
                }
                "java.check.unused-import" => {
                    add(
                        Fix::RemoveImport(range),
                        "java.fix.removeImport",
                        Vec::new(),
                    );
                    let unused = self
                        .semantic_diagnostics(file)
                        .iter()
                        .filter(|d| d.key == "java.check.unused-import")
                        .count();
                    if unused > 1 {
                        add(
                            Fix::RemoveUnusedImports,
                            "java.fix.removeUnusedImports",
                            Vec::new(),
                        );
                    }
                }
                bugs::STRING_EQUALITY => {
                    if expression_at(file, range, BINARY_EXPR).is_some() {
                        add(Fix::UseEquals(range), "java.fix.useEquals", Vec::new());
                    }
                }
                bugs::SELF_ASSIGNMENT => {
                    let statement = expression_at(file, range, ASSIGN_EXPR)
                        .and_then(|n| n.parent())
                        .filter(|p| p.kind() == EXPR_STMT);
                    if statement.is_some() {
                        add(
                            Fix::RemoveSelfAssignment(range),
                            "java.fix.removeAssignment",
                            Vec::new(),
                        );
                    }
                }
                key @ (unused::VARIABLE | unused::FIELD | unused::METHOD) => {
                    let name = problem.params.get("name").cloned().unwrap_or_default();
                    let at = range.start();
                    let Some(declaration) = declaration_at(file, at) else {
                        continue;
                    };
                    if removable(&declaration) {
                        let title = match key {
                            unused::VARIABLE => "java.fix.removeVariable",
                            unused::FIELD => "java.fix.removeField",
                            _ => "java.fix.removeMethod",
                        };
                        add(
                            Fix::RemoveDeclaration(at),
                            title,
                            vec![("name", name.clone())],
                        );
                    }
                    if suppress_target(&declaration)
                        .is_some_and(|t| suppress_warnings(&t).is_none())
                    {
                        add(
                            Fix::SuppressUnused(at),
                            "java.fix.suppressUnused",
                            vec![("name", name)],
                        );
                    }
                }
                _ => {}
            }
        }
        found
    }

    /// The classes a type written `written` (`List`, `Map.Entry`) may be imported from: the
    /// public top-level classes named as its first part, outside the file's package and
    /// `java.lang`; the JDK's first.
    fn importable(&self, file: &SourceFile, written: &str) -> Vec<String> {
        let simple = written.split('.').next().unwrap_or_default();
        if simple.is_empty() {
            return Vec::new();
        }
        let own = file.tree.package.clone().unwrap_or_default();
        let classes = &self.classes;
        let mut found: Vec<String> = classes
            .top_level_classes()
            .filter(|binary| {
                let (package, name) = binary.rsplit_once('.').unwrap_or(("", binary));
                name == simple
                    && !package.is_empty()
                    && package != own
                    && package != "java.lang"
                    && classes.exported(package)
                    && classes
                        .class(binary)
                        .is_none_or(|info| info.modifiers.has(Modifiers::PUBLIC))
            })
            .map(str::to_string)
            .collect();
        let rank = |binary: &str| {
            if binary.starts_with("java.") {
                0
            } else if binary.starts_with("javax.") {
                1
            } else {
                2
            }
        };
        found.sort_by(|a, b| (rank(a), a).cmp(&(rank(b), b)));
        found.truncate(IMPORTABLE);
        found
    }

    fn apply(&self, file: &SourceFile, fix: &Fix) -> Result<Rename, &'static str> {
        let mut edits = Edits::default();
        match fix {
            Fix::Import(binary) => {
                for edit in complete::import_edits(&file.root, std::slice::from_ref(binary)) {
                    let range = TextRange::new(to_size(edit.start), to_size(edit.end));
                    edits.replace(file, range, edit.insert);
                }
            }
            Fix::RemoveImport(range) => {
                let import = import_at(&file.root, *range).ok_or("java.fix.gone")?;
                remove_imports(&mut edits, file, &[import]);
            }
            Fix::RemoveUnusedImports => {
                let unused: Vec<SyntaxNode> = self
                    .semantic_diagnostics(file)
                    .iter()
                    .filter(|problem| problem.key == "java.check.unused-import")
                    .filter_map(|problem| {
                        let range = TextRange::new(to_size(problem.start), to_size(problem.end));
                        import_at(&file.root, range)
                    })
                    .collect();
                remove_imports(&mut edits, file, &unused);
            }
            Fix::RemoveDeclaration(at) => {
                let declaration = declaration_at(file, *at).ok_or("java.fix.gone")?;
                edits.remove_declaration(file, &declaration);
            }
            Fix::UseEquals(range) => {
                let node = expression_at(file, *range, BINARY_EXPR).ok_or("java.fix.gone")?;
                edits.replace(file, *range, equals_call(&node).ok_or("java.fix.gone")?);
            }
            Fix::RemoveSelfAssignment(range) => {
                let statement = expression_at(file, *range, ASSIGN_EXPR)
                    .and_then(|n| n.parent())
                    .filter(|p| p.kind() == EXPR_STMT)
                    .ok_or("java.fix.gone")?;
                edits.remove_declaration(file, &statement);
            }
            Fix::SuppressUnused(at) => {
                let target = declaration_at(file, *at)
                    .as_ref()
                    .and_then(suppress_target)
                    .ok_or("java.fix.gone")?;
                let (start, text) = suppression(file, &target);
                edits.replace(file, TextRange::empty(start), text);
            }
        }
        Ok(edits.finish())
    }
}

/// The expression of `kind` whose text, past trivia, is `range`.
fn expression_at(
    file: &SourceFile,
    range: TextRange,
    kind: devforge_syntax::SyntaxKind,
) -> Option<SyntaxNode> {
    let start = match file.root.covering_element(range) {
        NodeOrToken::Node(node) => node,
        NodeOrToken::Token(token) => token.parent(),
    };
    start
        .ancestors()
        .find(|n| n.kind() == kind && crate::trimmed(n) == Some(range))
}

/// `a.equals(b)` for the binary `a == b` (`!a.equals(b)` for `!=`), a string literal on the
/// right made the receiver so that a `null` on the left gives `false`.
fn equals_call(node: &SyntaxNode) -> Option<String> {
    let (lhs, rhs) = bugs::operands(node)?;
    let negated = node
        .children_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .any(|t| t.text() == "!=");
    let (receiver, argument) = if rhs.kind() == LITERAL && lhs.kind() != LITERAL {
        (rhs, lhs)
    } else {
        (lhs, rhs)
    };
    let text = |n: &SyntaxNode| n.text().to_string().trim().to_string();
    let receiver = match receiver.kind() {
        NAME_EXPR | LITERAL | METHOD_CALL | FIELD_ACCESS | PAREN_EXPR | ARRAY_ACCESS
        | THIS_EXPR => text(&receiver),
        _ => format!("({})", text(&receiver)),
    };
    let not = if negated { "!" } else { "" };
    Some(format!("{not}{receiver}.equals({})", text(&argument)))
}

/// The variable declarator or method whose name starts at `at`.
fn declaration_at(file: &SourceFile, at: TextSize) -> Option<SyntaxNode> {
    let ident = ident_at(&file.root, usize::from(at))?;
    ident
        .parent()
        .parent()
        .filter(|d| matches!(d.kind(), VARIABLE_DECLARATOR | METHOD_DECL))
}

/// Whether removing `declaration` changes nothing else: a method, or a variable whose
/// initializer calls, creates or assigns nothing.
fn removable(declaration: &SyntaxNode) -> bool {
    declaration.kind() == METHOD_DECL
        || !declaration.descendants().any(|n| {
            matches!(
                n.kind(),
                METHOD_CALL
                    | NEW_EXPR
                    | CONSTRUCTOR_CALL
                    | ASSIGN_EXPR
                    | PREFIX_EXPR
                    | POSTFIX_EXPR
            )
        })
}

/// What carries the annotation that suppresses the warning about `declaration`: its method,
/// field declaration or local variable declaration.
fn suppress_target(declaration: &SyntaxNode) -> Option<SyntaxNode> {
    if declaration.kind() == METHOD_DECL {
        return Some(declaration.clone());
    }
    declaration
        .parent()
        .filter(|p| matches!(p.kind(), FIELD_DECL | LOCAL_VAR_DECL))
}

/// Where `@SuppressWarnings("unused")` goes on `target`, and the text to insert there: before
/// its first token past comments, on a line of its own for a member.
fn suppression(file: &SourceFile, target: &SyntaxNode) -> (TextSize, String) {
    let start = target
        .descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .find(|t| !crate::is_trivia(t.kind()))
        .map_or(target.text_range().start(), |t| t.text_range().start());
    let annotation = "@SuppressWarnings(\"unused\")";
    if target.kind() == LOCAL_VAR_DECL {
        return (start, format!("{annotation} "));
    }
    let at = usize::from(start);
    let line_start = file.text[..at].rfind('\n').map_or(0, |i| i + 1);
    let indent = &file.text[line_start..at];
    if indent.trim().is_empty() {
        (start, format!("{annotation}\n{indent}"))
    } else {
        (start, format!("{annotation} "))
    }
}

/// The import declaration around `range`.
fn import_at(root: &SyntaxNode, range: TextRange) -> Option<SyntaxNode> {
    root.children()
        .filter(|c| c.kind() == IMPORT_DECL)
        .find(|import| import.text_range().contains_range(range))
}

/// Removes `imports`; with the last of a file go the empty lines after them, which would else
/// join those before.
fn remove_imports(edits: &mut Edits, file: &SourceFile, imports: &[SyntaxNode]) {
    let all: Vec<SyntaxNode> = file
        .root
        .children()
        .filter(|c| c.kind() == IMPORT_DECL)
        .collect();
    if let (Some(first), Some(last)) = (all.first(), all.last())
        && all.iter().all(|import| imports.contains(import))
    {
        let (start, end) = (
            first.text_range().start(),
            usize::from(last.text_range().end()),
        );
        let apart = |pair: &[SyntaxNode]| {
            let (from, to) = (pair[0].text_range().end(), pair[1].text_range().start());
            file.text[usize::from(from)..usize::from(to)]
                .trim()
                .is_empty()
        };
        // Nothing but white space between them, no comment.
        if all.windows(2).all(apart) {
            let after = &file.text[end..];
            let end = end + (after.len() - after.trim_start().len());
            edits.replace(file, TextRange::new(start, to_size(end)), String::new());
            return;
        }
    }
    for import in imports {
        edits.remove_declaration(file, import);
    }
}

fn to_size(at: impl TryInto<u32>) -> TextSize {
    TextSize::from(at.try_into().unwrap_or(u32::MAX))
}

#[cfg(test)]
#[path = "fixes_test.rs"]
mod tests;
