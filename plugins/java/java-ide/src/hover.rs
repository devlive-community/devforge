//! Hovers: what the name at an offset stands for, shown as its declaration's header as the
//! source writes it (modifiers, annotations, type, name, parameters, `throws`), the class or
//! package it is in, and its Javadoc.
//!
//! Only what the project's sources declare is described; a name declared in the JDK or a jar
//! has no answer here, so the next provider (a language server, which reads their sources and
//! documentation) is asked.

use devforge_java_syntax::kinds::{
    ANNOTATION, ANNOTATION_TYPE_DECL, BLOCK, BLOCK_COMMENT, CLASS_BODY, CLASS_DECL,
    COMPACT_CONSTRUCTOR_DECL, CONSTRUCTOR_DECL, DOC_COMMENT, ENUM_BODY, ENUM_CONSTANT, ENUM_DECL,
    FIELD_DECL, INTERFACE_DECL, LAMBDA_PARAM, LAMBDA_PARAMS, LINE_COMMENT, LOCAL_VAR_DECL,
    METHOD_DECL, MODIFIERS, NAME, PARAM, RECORD_COMPONENT, RECORD_DECL, TYPE_PARAM,
    VARIABLE_DECLARATOR, WHITESPACE,
};
use devforge_syntax::{NodeOrToken, SyntaxNode, TextRange, TextSize};

use super::{Place, Project, SourceFile, ident_at, place};
use crate::javadoc::Described;

/// What to show about a name: Markdown, and the bytes of the name it is about.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Hover {
    pub markdown: String,
    pub start: usize,
    pub end: usize,
}

/// The longest header shown whole; past it, a variable shows its type and name only.
const LONGEST_INITIALIZER: usize = 80;

impl Project {
    /// What to show about the name at `offset` (in bytes) of `file`: its declaration in the
    /// sources, or `None` when it is declared elsewhere or is not a name.
    pub fn hover(&self, file: &SourceFile, offset: usize) -> Option<Hover> {
        self.as_of(file, |project| {
            let token = ident_at(&file.root, offset)?;
            let range = token.text_range();
            let markdown = place(file, range)
                .and_then(|own| project.describe(&own))
                .or_else(|| {
                    project
                        .declaration_in(file, offset)
                        .iter()
                        .find_map(|found| project.describe(found))
                })?;
            Some(Hover {
                markdown,
                start: range.start().into(),
                end: range.end().into(),
            })
        })
    }

    /// The Markdown of the declaration whose name is at `at`; `None` if no declaration's name
    /// is there.
    fn describe(&self, at: &Place) -> Option<String> {
        let file = self.file(&at.path)?;
        let range = TextRange::new(
            TextSize::from(u32::try_from(at.start).ok()?),
            TextSize::from(u32::try_from(at.end).ok()?),
        );
        let token = file.root.covering_element(range).into_token()?;
        let name = token.parent();
        let text = token.text().to_string();
        // `x -> …`: the name is the lambda's only parameter.
        let declaration = if name.kind() == NAME {
            name.parent()?
        } else {
            return None;
        };
        let (header, documented) = match declaration.kind() {
            CLASS_DECL | INTERFACE_DECL | ENUM_DECL | RECORD_DECL | ANNOTATION_TYPE_DECL => (
                header(&declaration, |n| matches!(n.kind(), CLASS_BODY | ENUM_BODY)),
                declaration.clone(),
            ),
            METHOD_DECL | CONSTRUCTOR_DECL | COMPACT_CONSTRUCTOR_DECL => (
                header(&declaration, |n| n.kind() == BLOCK),
                declaration.clone(),
            ),
            VARIABLE_DECLARATOR => {
                let owner = declaration.parent()?;
                let mut written = header(&owner, |n| n.kind() == VARIABLE_DECLARATOR);
                let whole = header(&declaration, |_| false);
                let constant =
                    owner.kind() == FIELD_DECL && written.split(' ').any(|w| w == "final");
                written.push(' ');
                if constant && whole.len() <= LONGEST_INITIALIZER {
                    written.push_str(&whole);
                } else {
                    // The name (and any `[]`) before the initializer's `=`.
                    written.push_str(whole.split('=').next().unwrap_or_default().trim());
                }
                let documented = if owner.kind() == FIELD_DECL {
                    owner
                } else {
                    declaration.clone()
                };
                (written, documented)
            }
            PARAM | LAMBDA_PARAM | RECORD_COMPONENT | TYPE_PARAM => {
                (header(&declaration, |_| false), declaration.clone())
            }
            LAMBDA_PARAMS => (text, declaration.clone()),
            ENUM_CONSTANT => {
                let owner = declaration.ancestors().find(|n| n.kind() == ENUM_DECL)?;
                let enum_name = owner.children().find(|c| c.kind() == NAME)?;
                (
                    format!("{} {text}", enum_name.text().to_string().trim()),
                    declaration.clone(),
                )
            }
            _ => return None,
        };
        if header.is_empty() {
            return None;
        }
        let mut markdown = String::new();
        if let Some(container) = container(file, &declaration) {
            markdown.push_str(&format!("<code>{}</code>\n\n", escape(&container)));
        }
        markdown.push_str("```java\n");
        markdown.push_str(&header);
        markdown.push_str("\n```");
        if let Some(doc) = doc_comment(&documented) {
            let doc = crate::javadoc::to_markdown(&doc);
            if !doc.is_empty() {
                markdown.push_str("\n\n");
                markdown.push_str(&doc);
            }
        }
        Some(markdown)
    }
}

/// The text of `node` up to its first child `stop` is true of: comments left out, each run of
/// whitespace one space (none where a line break only wraps a list), and each annotation of
/// its modifiers on a line of its own.
fn header(node: &SyntaxNode, stop: impl Fn(&SyntaxNode) -> bool) -> String {
    let mut out = String::new();
    // Whitespace before the next token: none, a space, or a line break of the source.
    let mut space = Gap::None;
    for child in node.children_with_tokens() {
        let tokens: Vec<_> = match child {
            NodeOrToken::Node(child) if stop(&child) => break,
            NodeOrToken::Node(child) => child
                .descendants_with_tokens()
                .filter_map(NodeOrToken::into_token)
                .collect(),
            NodeOrToken::Token(token) => vec![token],
        };
        for token in tokens {
            match token.kind() {
                WHITESPACE if token.text().contains('\n') => space = Gap::Break,
                WHITESPACE | LINE_COMMENT | BLOCK_COMMENT | DOC_COMMENT => {
                    space = space.max(Gap::Space);
                }
                _ => {
                    let text = token.text();
                    let annotation = token
                        .parent()
                        .ancestors()
                        .find(|n| n.kind() == ANNOTATION)
                        .filter(|a| {
                            a.parent().is_some_and(|m| {
                                m.kind() == MODIFIERS && m.parent().as_ref() == Some(node)
                            })
                        });
                    let ends_annotation = annotation
                        .as_ref()
                        .is_some_and(|a| a.text_range().end() == token.text_range().end());
                    let wraps = out.ends_with(['(', '<', '[', '{'])
                        || text.starts_with([')', '>', ']', '}', ',']);
                    if !out.is_empty() && !out.ends_with('\n') {
                        match space {
                            Gap::Break if wraps => {}
                            Gap::Space | Gap::Break => out.push(' '),
                            Gap::None => {}
                        }
                    }
                    space = Gap::None;
                    out.push_str(text);
                    if ends_annotation {
                        out.push('\n');
                    }
                }
            }
        }
    }
    // A declaration with no body ends with `;`, which a header leaves out.
    out.trim_end_matches(';').trim().to_string()
}

/// Whitespace between tokens of a header, least first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Gap {
    None,
    Space,
    Break,
}

/// What the doc comment of the declaration named at bytes `start..end` of `file` says.
pub(crate) fn described(file: &SourceFile, start: usize, end: usize) -> Option<Described> {
    let range = TextRange::new(
        TextSize::from(u32::try_from(start).ok()?),
        TextSize::from(u32::try_from(end).ok()?),
    );
    let name = file.root.covering_element(range).into_token()?.parent();
    let mut declaration = name.parent()?;
    if declaration.kind() == VARIABLE_DECLARATOR {
        declaration = declaration.parent()?;
    }
    doc_comment(&declaration).map(|comment| crate::javadoc::described(&comment))
}

/// The doc comment of `declaration`: its own first token, or just before it.
fn doc_comment(declaration: &SyntaxNode) -> Option<String> {
    let own = declaration
        .children_with_tokens()
        .take_while(|e| e.as_token().is_some())
        .filter_map(NodeOrToken::into_token)
        .find(|t| t.kind() == DOC_COMMENT);
    if let Some(own) = own {
        return Some(own.text().to_string());
    }
    let mut before = declaration.prev_sibling_or_token();
    while let Some(element) = before {
        match element.kind() {
            WHITESPACE | LINE_COMMENT | BLOCK_COMMENT => before = element.prev_sibling_or_token(),
            DOC_COMMENT => return element.into_token().map(|t| t.text().to_string()),
            _ => return None,
        }
    }
    None
}

/// Where `declaration` is: the class around it, or the package of a top-level type.
fn container(file: &SourceFile, declaration: &SyntaxNode) -> Option<String> {
    let classes: Vec<String> = declaration
        .ancestors()
        .skip(1)
        .filter(|n| {
            matches!(
                n.kind(),
                CLASS_DECL | INTERFACE_DECL | ENUM_DECL | RECORD_DECL | ANNOTATION_TYPE_DECL
            )
        })
        .filter_map(|n| n.children().find(|c| c.kind() == NAME))
        .map(|n| n.text().to_string().trim().to_string())
        .collect();
    let local = declaration
        .ancestors()
        .skip(1)
        .any(|n| matches!(n.kind(), BLOCK | LOCAL_VAR_DECL));
    let mut path: Vec<String> = file.tree.package.iter().cloned().collect();
    path.extend(classes.into_iter().rev());
    if path.is_empty() || local {
        return None;
    }
    Some(path.join("."))
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
#[path = "hover_test.rs"]
mod tests;
