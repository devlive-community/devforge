//! Inline: a local variable, a constant or a field, or a method whose body is one expression,
//! written out where it is used.
//!
//! What is inlined is what the name at the offset declares or stands for. Each use gets the
//! variable's initializer, or the method's expression with its parameters written as the
//! call's arguments, in parentheses where the use needs them. Inlining every use removes the
//! declaration; from a use, that one alone can be inlined and the declaration kept.

use devforge_java_hir::{Body, Expr};
use devforge_java_resolve::{BodyNames, NameRef};
use devforge_java_syntax::kinds::{
    self, ANNOTATION, ARGUMENTS, ARRAY_ACCESS, ARRAY_INIT, ASSIGN_EXPR, BLOCK, CLASS_LITERAL,
    COMMA, CONSTRUCTOR_DECL, DOT3, EXPR_STMT, FIELD_ACCESS, FIELD_DECL, FINAL_KW, IF_STMT, LITERAL,
    LOCAL_VAR_DECL, METHOD_CALL, METHOD_DECL, METHOD_REF, MODIFIERS, NAME, NAME_EXPR, NEW_EXPR,
    PARAM, PARAM_LIST, PAREN_EXPR, POSTFIX_EXPR, PREFIX_EXPR, RETURN_STMT, STATIC_KW, THIS_EXPR,
    VARIABLE_DECLARATOR, WHILE_STMT,
};
use devforge_syntax::{SyntaxNode, TextRange, TextSize};

use super::{
    Place, Project, Reader, Rename, RenameConflict, RenameEdit, SourceFile, ident_at, place,
};

/// What an inline at an offset can do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inlining {
    Target {
        /// `variable`, `constant`, `field` or `method`.
        kind: &'static str,
        name: String,
        /// How many uses there are.
        occurrences: usize,
        /// Whether the offset is at one use, which can be inlined alone.
        here: bool,
    },
    /// Why it cannot: a message key of the plugin.
    Problem(&'static str),
    Nothing,
}

/// What is inlined.
struct Subject {
    kind: &'static str,
    name: String,
    /// The declaration: the variable's declarator, or the method.
    declaration: SyntaxNode,
    /// Its file's path.
    path: std::path::PathBuf,
    /// The identifier asked about, when it is a use.
    here: Option<Place>,
    /// The uses, by the identifier.
    uses: Vec<Place>,
}

impl Project {
    /// What can be inlined at `offset` (bytes) of `file`, which may be newer than the
    /// project's copy of it.
    pub fn prepare_inline(&self, file: &SourceFile, offset: usize) -> Inlining {
        self.as_of(file, |project| match project.inline_subject(file, offset) {
            Ok(Some(subject)) => match project.inlined_text(&subject) {
                Err(problem) => Inlining::Problem(problem),
                Ok(_) => Inlining::Target {
                    kind: subject.kind,
                    name: subject.name.clone(),
                    occurrences: subject.uses.len(),
                    here: subject.here.is_some(),
                },
            },
            Ok(None) => Inlining::Nothing,
            Err(problem) => Inlining::Problem(problem),
        })
    }

    /// The edits that inline what the name at `offset` stands for: at every use, removing the
    /// declaration, when `all`; else at the use at `offset` alone.
    pub fn inline(
        &self,
        file: &SourceFile,
        offset: usize,
        all: bool,
    ) -> Result<Rename, &'static str> {
        self.as_of(file, |project| {
            let subject = project
                .inline_subject(file, offset)?
                .ok_or("java.inline.nothing")?;
            project.inline_edits(&subject, all)
        })
    }

    fn inline_subject(
        &self,
        file: &SourceFile,
        offset: usize,
    ) -> Result<Option<Subject>, &'static str> {
        let Some(token) = ident_at(&file.root, offset) else {
            return Ok(None);
        };
        let name = token.text().to_string();
        let declarations = self.declaration_in(file, offset);
        let (declared_at, here) = match declarations.as_slice() {
            [] => match place(file, token.text_range()) {
                Some(own) => (own, None),
                None => return Ok(None),
            },
            [one] => (one.clone(), place(file, token.text_range())),
            _ => return Err("java.inline.ambiguous"),
        };
        let here = here.filter(|h| *h != declared_at);
        let Some(source) = self.file(&declared_at.path) else {
            return Err("java.inline.not-in-sources");
        };
        let Some(ident) = ident_at(&source.root, declared_at.start) else {
            return Ok(None);
        };
        let Some(declaration) = ident.parent().parent() else {
            return Ok(None);
        };
        let kind = match declaration.kind() {
            VARIABLE_DECLARATOR => match declaration.parent().map(|p| p.kind()) {
                Some(LOCAL_VAR_DECL) => "variable",
                Some(FIELD_DECL) => {
                    let field = declaration.parent().unwrap_or_else(|| declaration.clone());
                    if has_modifier(&field, STATIC_KW) && has_modifier(&field, FINAL_KW) {
                        "constant"
                    } else {
                        "field"
                    }
                }
                _ => return Err("java.inline.cannot"),
            },
            METHOD_DECL => "method",
            CONSTRUCTOR_DECL => return Err("java.inline.constructor"),
            _ => return Err("java.inline.cannot"),
        };
        let at = declared_at.start;
        let uses: Vec<Place> = self
            .usages_in(source, at)
            .into_iter()
            .filter(|u| *u != declared_at)
            .collect();
        Ok(Some(Subject {
            kind,
            name,
            declaration,
            path: declared_at.path,
            here,
            uses,
        }))
    }

    /// The text a use gets, as the declaration writes it, or why there is none.
    fn inlined_text(&self, subject: &Subject) -> Result<SyntaxNode, &'static str> {
        let declaration = &subject.declaration;
        if subject.kind == "method" {
            return method_expression(declaration);
        }
        let init = declaration
            .children()
            .filter(|c| c.kind() != NAME)
            .find(|c| !matches!(c.kind(), kinds::DIM))
            .ok_or("java.inline.no-initializer")?;
        if init.kind() == ARRAY_INIT {
            return Err("java.inline.array-initializer");
        }
        for place in &subject.uses {
            if let Some(node) = self.use_node(place)
                && written(&node)
            {
                return Err("java.inline.written");
            }
        }
        Ok(init)
    }

    /// The expression of a use: the name, the field access or the call it is the name of.
    fn use_node(&self, at: &Place) -> Option<SyntaxNode> {
        let file = self.file(&at.path)?;
        let ident = ident_at(&file.root, at.start)?;
        let name = ident.parent();
        if name.kind() != NAME {
            return None;
        }
        let parent = name.parent()?;
        match parent.kind() {
            NAME_EXPR => {
                let outer = parent.parent();
                // `this.x`, `Type.X`: the access is the use.
                Some(match outer {
                    Some(o)
                        if o.kind() == FIELD_ACCESS
                            && o.children().last().as_ref() == Some(&parent) =>
                    {
                        o
                    }
                    _ => parent,
                })
            }
            FIELD_ACCESS | METHOD_CALL | METHOD_REF => Some(parent),
            _ => None,
        }
    }

    fn inline_edits(&self, subject: &Subject, all: bool) -> Result<Rename, &'static str> {
        let source = self
            .file(&subject.path)
            .ok_or("java.inline.not-in-sources")?;
        let expression = self.inlined_text(subject)?;
        let mut out = Edits::default();
        let uses: Vec<&Place> = match (&subject.here, all) {
            (Some(here), false) => subject.uses.iter().filter(|u| *u == here).collect(),
            (None, false) => return Err("java.inline.nothing"),
            _ => subject.uses.iter().collect(),
        };
        let calls_something = expression
            .descendants()
            .any(|n| matches!(n.kind(), METHOD_CALL | NEW_EXPR));
        if subject.kind == "variable" && calls_something && uses.len() > 1 {
            out.conflicts.push(conflict(
                "warning",
                "java.inline.side-effects",
                vec![("name", subject.name.clone())],
                place(source, expression.text_range()),
            ));
        }
        let declaring_class = Reader::new(self, source)
            .enclosing_classes(&subject.declaration)
            .into_iter()
            .next();
        // The method's parameters and the lambdas' are no names of the class.
        let own: Vec<String> = subject
            .declaration
            .descendants()
            .filter(|n| matches!(n.kind(), PARAM | kinds::LAMBDA_PARAM | kinds::LAMBDA_PARAMS))
            .flat_map(|n| n.descendants_with_tokens())
            .filter_map(|e| e.into_token())
            .filter(|t| t.kind() == kinds::IDENT)
            .map(|t| t.text().to_string())
            .collect();
        let unqualified = unqualified_names(&expression, &own);
        for at in uses {
            let Some(file) = self.file(&at.path) else {
                continue;
            };
            let Some(node) = self.use_node(at) else {
                continue;
            };
            let elsewhere = declaring_class.as_ref().is_some_and(|class| {
                !Reader::new(self, file)
                    .enclosing_classes(&node)
                    .contains(class)
            });
            let text = if subject.kind == "method" {
                if node.kind() == METHOD_REF {
                    out.conflicts.push(conflict(
                        "error",
                        "java.inline.method.reference",
                        Vec::new(),
                        Some(at.clone()),
                    ));
                    continue;
                }
                if node.kind() != METHOD_CALL {
                    continue;
                }
                let qualified = node
                    .children()
                    .next()
                    .is_some_and(|first| !matches!(first.kind(), NAME | THIS_EXPR));
                if unqualified && (qualified || elsewhere) {
                    out.conflicts.push(conflict(
                        "warning",
                        "java.inline.context",
                        Vec::new(),
                        Some(at.clone()),
                    ));
                }
                if node.parent().is_some_and(|p| p.kind() == EXPR_STMT)
                    || !returns_void(&subject.declaration)
                {
                    called(source, &subject.declaration, &expression, &node)?
                } else {
                    return Err("java.inline.method.void-value");
                }
            } else {
                if elsewhere && unqualified {
                    out.conflicts.push(conflict(
                        "warning",
                        "java.inline.context",
                        Vec::new(),
                        Some(at.clone()),
                    ));
                }
                written_text(&source.text, &expression)
            };
            let fitted = fit(&text, &expression, &node);
            out.replace(file, node.text_range(), fitted);
        }
        if all {
            if out
                .conflicts
                .iter()
                .any(|c| c.key == "java.inline.method.reference")
            {
                // The declaration stays for the references that use it.
            } else {
                out.remove_declaration(source, &subject.declaration);
            }
        }
        Ok(out.finish())
    }
}

/// The one expression a method's body is: what it returns, or its only statement's.
fn method_expression(method: &SyntaxNode) -> Result<SyntaxNode, &'static str> {
    let block = method
        .children()
        .find(|c| c.kind() == BLOCK)
        .ok_or("java.inline.method.abstract")?;
    let statements: Vec<SyntaxNode> = block.children().collect();
    let [statement] = statements.as_slice() else {
        return Err("java.inline.method.complex");
    };
    let expression = match statement.kind() {
        RETURN_STMT | EXPR_STMT => statement.children().next(),
        _ => None,
    };
    let expression = expression.ok_or("java.inline.method.complex")?;
    let varargs = method
        .children()
        .filter(|c| c.kind() == PARAM_LIST)
        .flat_map(|l| l.children())
        .filter(|p| p.kind() == PARAM)
        .any(|p| p.children_with_tokens().any(|t| t.kind() == DOT3));
    if varargs {
        return Err("java.inline.method.varargs");
    }
    let name = method
        .children()
        .find(|c| c.kind() == NAME)
        .map(|n| n.text().to_string());
    let recursive = expression.descendants().any(|n| {
        n.kind() == METHOD_CALL
            && n.children()
                .find(|c| c.kind() == NAME)
                .map(|c| c.text().to_string())
                == name
    });
    if recursive {
        return Err("java.inline.method.recursive");
    }
    if has_annotation(method, "Override") {
        return Err("java.inline.method.overrides");
    }
    Ok(expression)
}

/// The method's expression for the call `call`: its parameters written as the arguments.
fn called(
    source: &SourceFile,
    method: &SyntaxNode,
    expression: &SyntaxNode,
    call: &SyntaxNode,
) -> Result<String, &'static str> {
    let (body, map) = Body::lower(method);
    let names = BodyNames::resolve(&body);
    let args: Vec<SyntaxNode> = call
        .children()
        .find(|c| c.kind() == ARGUMENTS)
        .map(|a| a.children().collect())
        .unwrap_or_default();
    if args.len() != body.params.len() {
        return Err("java.inline.method.arguments");
    }
    let range = expression.text_range();
    let mut swaps: Vec<(usize, usize, String)> = Vec::new();
    for (id, expr) in body.exprs() {
        if !matches!(expr, Expr::Name(_)) {
            continue;
        }
        let Some(NameRef::Local(pat)) = names.name(id) else {
            continue;
        };
        let Some(index) = body.params.iter().position(|p| *p == pat) else {
            continue;
        };
        let Some((kind, at)) = map.expr_syntax(id) else {
            continue;
        };
        if !range.contains_range(at) {
            continue;
        }
        let Some(node) = devforge_java_resolve::node_at(method, kind, at) else {
            continue;
        };
        let argument = &args[index];
        let text = argument.text().to_string().trim().to_string();
        swaps.push((
            at.start().into(),
            at.end().into(),
            fit(&text, argument, &node),
        ));
    }
    swaps.sort_by_key(|s| s.0);
    let text = &source.text;
    let mut out = String::new();
    let mut last = usize::from(range.start());
    for (start, end, written) in swaps {
        out.push_str(&text[last..start]);
        out.push_str(&written);
        last = end;
    }
    out.push_str(&text[last..usize::from(range.end())]);
    Ok(out.trim().to_string())
}

/// The text of `node` in `text`, trimmed.
fn written_text(text: &str, node: &SyntaxNode) -> String {
    let range = node.text_range();
    text[usize::from(range.start())..usize::from(range.end())]
        .trim()
        .to_string()
}

/// `text`, the code of `expression`, as it stands in place of `at`: in parentheses unless it
/// is a primary expression or `at` is where any expression fits.
fn fit(text: &str, expression: &SyntaxNode, at: &SyntaxNode) -> String {
    let primary = matches!(
        expression.kind(),
        NAME_EXPR
            | LITERAL
            | METHOD_CALL
            | FIELD_ACCESS
            | ARRAY_ACCESS
            | THIS_EXPR
            | PAREN_EXPR
            | CLASS_LITERAL
    ) || (expression.kind() == NEW_EXPR
        && at
            .parent()
            .is_some_and(|p| p.kind() != FIELD_ACCESS && p.kind() != METHOD_CALL));
    let loose = at.parent().is_some_and(|p| match p.kind() {
        ARGUMENTS | VARIABLE_DECLARATOR | RETURN_STMT | EXPR_STMT | PAREN_EXPR => true,
        IF_STMT | WHILE_STMT => true,
        ASSIGN_EXPR => p.children().next().as_ref() != Some(at),
        _ => false,
    });
    if primary || loose {
        text.to_string()
    } else {
        format!("({text})")
    }
}

/// Whether the use `node` stores into what it names: an assignment's target, `++`, `--`.
fn written(node: &SyntaxNode) -> bool {
    let mut outer = node.clone();
    while let Some(parent) = outer.parent().filter(|p| p.kind() == PAREN_EXPR) {
        outer = parent;
    }
    let Some(parent) = outer.parent() else {
        return false;
    };
    (parent.kind() == ASSIGN_EXPR && parent.children().next().as_ref() == Some(&outer))
        || (matches!(parent.kind(), PREFIX_EXPR | POSTFIX_EXPR)
            && parent
                .children_with_tokens()
                .any(|t| matches!(t.kind(), kinds::PLUS2 | kinds::MINUS2)))
}

/// Whether `expression` names something without saying whose: a simple name or an
/// unqualified call, `this` or `super`.
fn unqualified_names(expression: &SyntaxNode, own: &[String]) -> bool {
    expression.descendants().any(|n| match n.kind() {
        THIS_EXPR | kinds::SUPER_EXPR => true,
        NAME_EXPR if own.contains(&n.text().to_string().trim().to_string()) => false,
        NAME_EXPR => !n.parent().is_some_and(|p| {
            matches!(p.kind(), FIELD_ACCESS | METHOD_CALL)
                && p.children().next().as_ref() == Some(&n)
                && n.text().to_string().starts_with(char::is_uppercase)
        }),
        METHOD_CALL => n.children().next().is_some_and(|c| c.kind() == NAME),
        _ => false,
    })
}

fn returns_void(method: &SyntaxNode) -> bool {
    method
        .children()
        .take_while(|c| c.kind() != NAME)
        .any(|c| c.children_with_tokens().any(|t| t.kind() == kinds::VOID_KW))
}

fn has_modifier(declaration: &SyntaxNode, kind: devforge_syntax::SyntaxKind) -> bool {
    declaration
        .children()
        .filter(|c| c.kind() == MODIFIERS)
        .any(|m| m.children_with_tokens().any(|t| t.kind() == kind))
}

fn has_annotation(declaration: &SyntaxNode, name: &str) -> bool {
    declaration
        .children()
        .filter(|c| c.kind() == MODIFIERS)
        .flat_map(|m| m.children())
        .filter(|c| c.kind() == ANNOTATION)
        .any(|a| {
            let text = a.text().to_string();
            let text = text.trim_start_matches('@').trim();
            text == name || text.ends_with(&format!(".{name}"))
        })
}

pub(super) fn conflict(
    severity: &'static str,
    key: &'static str,
    params: Vec<(&'static str, String)>,
    at: Option<Place>,
) -> RenameConflict {
    RenameConflict {
        severity,
        key,
        params,
        at,
    }
}

/// The edits made so far.
#[derive(Default)]
pub(super) struct Edits {
    pub(super) edits: Vec<RenameEdit>,
    pub(super) conflicts: Vec<RenameConflict>,
}

impl Edits {
    pub(super) fn replace(&mut self, file: &SourceFile, range: TextRange, text: String) {
        let (start, end) = (usize::from(range.start()), usize::from(range.end()));
        self.edits.push(RenameEdit {
            path: file.path.clone(),
            start,
            end,
            old: file.text[start..end].to_string(),
            text,
            category: "code",
        });
    }

    /// Removes a declarator (with its comma, when its declaration has others) or a method,
    /// with the lines it stood on alone.
    pub(super) fn remove_declaration(&mut self, file: &SourceFile, declaration: &SyntaxNode) {
        let whole = match declaration.kind() {
            VARIABLE_DECLARATOR => {
                let Some(parent) = declaration.parent() else {
                    return;
                };
                let declarators = parent
                    .children()
                    .filter(|c| c.kind() == VARIABLE_DECLARATOR)
                    .count();
                if declarators > 1 {
                    // `a = 1, b = 2`: the declarator and the comma before it, or after it.
                    let before = declaration
                        .prev_sibling_or_token()
                        .into_iter()
                        .flat_map(|e| std::iter::successors(Some(e), |e| e.prev_sibling_or_token()))
                        .find(|e| e.kind() == COMMA);
                    let range = declaration.text_range();
                    let range = match before {
                        Some(comma) => TextRange::new(comma.text_range().start(), range.end()),
                        None => {
                            let after =
                                std::iter::successors(declaration.next_sibling_or_token(), |e| {
                                    e.next_sibling_or_token()
                                })
                                .find(|e| e.kind() == COMMA);
                            match after {
                                Some(comma) => {
                                    let next = comma
                                        .next_sibling_or_token()
                                        .filter(|e| e.kind() == kinds::WHITESPACE)
                                        .map_or(comma.text_range().end(), |w| w.text_range().end());
                                    TextRange::new(range.start(), next)
                                }
                                None => range,
                            }
                        }
                    };
                    self.replace(file, range, String::new());
                    return;
                }
                parent
            }
            _ => declaration.clone(),
        };
        let text = &file.text;
        let mut start = usize::from(whole.text_range().start());
        let mut end = usize::from(whole.text_range().end());
        let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
        let line_end = text[end..].find('\n').map_or(text.len(), |i| end + i);
        if text[line_start..start].trim().is_empty() && text[end..line_end].trim().is_empty() {
            start = line_start;
            end = (line_end + 1).min(text.len());
            // A method leaves no blank line twice.
            if whole.kind() == METHOD_DECL && start > 0 {
                let previous_start = text[..start - 1].rfind('\n').map_or(0, |i| i + 1);
                if text[previous_start..start].trim().is_empty() {
                    start = previous_start;
                }
            }
        }
        let range = TextRange::new(to_size(start), to_size(end));
        self.replace(file, range, String::new());
    }

    pub(super) fn finish(mut self) -> Rename {
        self.edits
            .sort_by(|a, b| (&a.path, a.start, a.end).cmp(&(&b.path, b.start, b.end)));
        self.edits
            .dedup_by(|a, b| a.path == b.path && a.start == b.start && a.end == b.end);
        Rename {
            edits: self.edits,
            moved: Vec::new(),
            deleted: Vec::new(),
            conflicts: self.conflicts,
        }
    }
}

fn to_size(at: usize) -> TextSize {
    TextSize::from(u32::try_from(at).unwrap_or(u32::MAX))
}

#[cfg(test)]
#[path = "inline_test.rs"]
mod tests;
