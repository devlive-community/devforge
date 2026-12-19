//! Extract method: selected statements, or an expression, into a private method of the class,
//! called where they were.
//!
//! The locals the code reads but does not declare become the method's parameters, in the
//! order the code first uses them. A local it declares or assigns that is read after it is
//! returned: one at most. Code that returns, or breaks out of or continues something around
//! it, stays where it is. The method is static where the code is in a static context, takes
//! the type parameters of the method around it when its types use them, and throws what that
//! method throws.

use std::collections::HashMap;

use devforge_java_hir::{Body, BodySourceMap, Expr, ExprId, Pat, PatId, Stmt};
use devforge_java_resolve::{BodyNames, NameRef, is_body_owner};
use devforge_java_stubs::{Primitive, TypeRef};
use devforge_java_syntax::kinds::{
    BLOCK, BREAK_STMT, CLASS_BODY, CONSTRUCTOR_CALL, CONTINUE_STMT, DO_STMT, ENUM_BODY, EXPR_STMT,
    FOR_EACH_STMT, FOR_STMT, IDENT, LABELED_STMT, LAMBDA_EXPR, NAME, RETURN_STMT, SWITCH_EXPR,
    SWITCH_GROUP, SWITCH_LABEL, SWITCH_STMT, THROWS_CLAUSE, TYPE_PARAM, TYPE_PARAMS, WHILE_STMT,
    YIELD_STMT,
};
use devforge_syntax::{NodeOrToken, SyntaxNode, TextRange, TextSize};

use super::super::complete::expected::expr_type;
use super::super::generate::Names;
use super::super::rename::valid;
use super::super::{Project, Reader, Rename, SourceFile, Walk};
use super::{
    ExtractChoice, ExtractTarget, Extracting, Extraction, Selected, error, extractable, is_static,
    line_indent, member_indent, one_line, selected,
};

/// The code extracted.
struct Piece<'a> {
    reader: Reader<'a>,
    owner: SyntaxNode,
    body: Body,
    map: BodySourceMap,
    names: BodyNames,
    /// What the call replaces.
    range: TextRange,
    /// The statements, or none for an expression.
    statements: Vec<SyntaxNode>,
    /// The expression without its parentheses, for an expression.
    expr: Option<SyntaxNode>,
}

/// What the code returns to where it was.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Output {
    /// A local it declares: declared again where it was.
    Declared { name: String, ty: String },
    /// A local declared before it and assigned in it.
    Assigned { name: String, ty: String },
}

/// The method made of the piece.
struct Plan {
    returns: String,
    /// The classes its types need imported.
    imports: Vec<String>,
    parameters: Vec<(String, String)>,
    /// Locals assigned but not read before: declared first in the method.
    locals: Vec<(String, String)>,
    output: Option<Output>,
}

/// What the selection is: code to extract, or the expressions around the cursor.
enum Chosen<'a> {
    Piece(Box<Piece<'a>>),
    Choices(Vec<ExtractChoice>),
}

impl Project {
    pub(super) fn prepare_method(&self, file: &SourceFile, start: usize, end: usize) -> Extracting {
        let piece = match self.piece(file, start, end) {
            Ok(Chosen::Piece(piece)) => piece,
            Ok(Chosen::Choices(choices)) => return Extracting::Choose(choices),
            Err(problem) => return Extracting::Problem(problem),
        };
        match plan(&piece) {
            Ok(plan) => Extracting::Target(ExtractTarget {
                start: piece.range.start().into(),
                end: piece.range.end().into(),
                type_name: plan.returns.clone(),
                names: vec![free_name(&piece, "extracted")],
                occurrences: 1,
                parameters: plan
                    .parameters
                    .iter()
                    .map(|(name, ty)| format!("{ty} {name}"))
                    .collect(),
            }),
            Err(problem) => Extracting::Problem(problem),
        }
    }

    pub(super) fn extract_method(
        &self,
        file: &SourceFile,
        start: usize,
        end: usize,
        name: &str,
    ) -> Result<Rename, &'static str> {
        let piece = match self.piece(file, start, end)? {
            Chosen::Piece(piece) => piece,
            Chosen::Choices(_) => return Err("java.extract.nothing"),
        };
        if !valid(name, false) {
            return Err("java.extract.invalid-name");
        }
        let plan = plan(&piece)?;
        let mut out = Extraction {
            file,
            edits: Vec::new(),
            conflicts: Vec::new(),
        };
        let class = piece
            .reader
            .enclosing_classes(&piece.owner)
            .into_iter()
            .next();
        let clash = class.as_ref().is_some_and(|class| {
            piece
                .reader
                .members
                .methods(class, name)
                .iter()
                .any(|(_, method)| method.parameters.len() == plan.parameters.len())
        });
        if clash {
            out.conflicts.push(error(
                "java.extract.method.exists",
                vec![("name", name.to_string())],
                None,
            ));
        }
        let arguments: Vec<&str> = plan.parameters.iter().map(|(n, _)| n.as_str()).collect();
        let call = format!("{name}({})", arguments.join(", "));
        let replacement = match (&plan.output, piece.statements.is_empty()) {
            (_, true) => call,
            (Some(Output::Declared { name, ty }), false) => format!("{ty} {name} = {call};"),
            (Some(Output::Assigned { name, .. }), false) => format!("{name} = {call};"),
            (None, false) => format!("{call};"),
        };
        out.edit(
            file,
            piece.range.start().into(),
            piece.range.end().into(),
            replacement,
        );
        let (at, method) = method_text(&piece, &plan, name)?;
        out.edit(file, at, at, method);
        out.import(&plan.imports);
        Ok(out.finish())
    }

    /// The statements or the expression at `start..end`.
    fn piece<'p>(
        &'p self,
        file: &'p SourceFile,
        start: usize,
        end: usize,
    ) -> Result<Chosen<'p>, &'static str> {
        let reader = Reader::new(self, file);
        let text = &file.text;
        let (start, end) = (start.min(text.len()), end.min(text.len()));
        let (start, end) = (start.min(end), start.max(end));
        let chosen = &text[start..end];
        let start = start + (chosen.len() - chosen.trim_start().len());
        let end = start.max(end - (chosen.len() - chosen.trim_end().len()));
        if start < end
            && let Some(statements) = statements_at(&file.root, start, end)
        {
            let owner = statements[0]
                .ancestors()
                .find(is_body_owner)
                .ok_or("java.extract.not-in-code")?;
            return Ok(Chosen::Piece(Box::new(piece_of(
                reader,
                owner,
                TextRange::new(to_size(start), to_size(end)),
                statements,
                None,
            ))));
        }
        let node = match selected(file, start, end) {
            Selected::One(node) => node,
            Selected::Many(nodes) => {
                return Ok(Chosen::Choices(
                    nodes
                        .iter()
                        .map(|n| ExtractChoice {
                            start: n.text_range().start().into(),
                            end: n.text_range().end().into(),
                            text: one_line(&n.text().to_string()),
                        })
                        .collect(),
                ));
            }
            Selected::Problem(problem) => {
                return Err(if problem == "java.extract.not-expression" {
                    "java.extract.method.not-code"
                } else {
                    problem
                });
            }
            Selected::Nothing => return Err("java.extract.nothing"),
        };
        if !extractable(&node) {
            return Err("java.extract.cannot");
        }
        let owner = node
            .ancestors()
            .find(is_body_owner)
            .ok_or("java.extract.not-in-code")?;
        let inner = super::innermost(&node);
        let range = node.text_range();
        Ok(Chosen::Piece(Box::new(piece_of(
            reader,
            owner,
            range,
            Vec::new(),
            Some(inner),
        ))))
    }
}

fn to_size(at: usize) -> TextSize {
    TextSize::from(u32::try_from(at).unwrap_or(u32::MAX))
}

fn piece_of<'a>(
    reader: Reader<'a>,
    owner: SyntaxNode,
    range: TextRange,
    statements: Vec<SyntaxNode>,
    expr: Option<SyntaxNode>,
) -> Piece<'a> {
    let (body, map) = Body::lower(&owner);
    let names = BodyNames::resolve(&body);
    Piece {
        reader,
        owner,
        body,
        map,
        names,
        range,
        statements,
        expr,
    }
}

/// The statements of one block or switch group that `start..end` covers exactly.
fn statements_at(root: &SyntaxNode, start: usize, end: usize) -> Option<Vec<SyntaxNode>> {
    let range = TextRange::new(to_size(start), to_size(end));
    let covering = match root.covering_element(range) {
        NodeOrToken::Node(node) => node,
        NodeOrToken::Token(token) => token.parent(),
    };
    covering
        .ancestors()
        .filter(|n| matches!(n.kind(), BLOCK | SWITCH_GROUP))
        .find_map(|container| {
            let inside: Vec<SyntaxNode> = container
                .children()
                .filter(|c| c.kind() != SWITCH_LABEL)
                .filter(|c| range.contains_range(c.text_range()))
                .collect();
            let first = inside.first()?;
            let last = inside.last()?;
            (first.text_range().start() == range.start() && last.text_range().end() == range.end())
                .then_some(inside)
        })
}

impl Piece<'_> {
    fn walk(&self) -> Walk<'_, '_> {
        Walk {
            reader: &self.reader,
            owner: &self.owner,
            body: &self.body,
            map: &self.map,
            names: &self.names,
        }
    }

    fn inside(&self, range: TextRange) -> bool {
        self.range.contains_range(range)
    }

    /// The nodes of the piece and those under them.
    fn nodes(&self) -> Vec<SyntaxNode> {
        match &self.expr {
            Some(expr) => expr.descendants().collect(),
            None => self
                .statements
                .iter()
                .flat_map(SyntaxNode::descendants)
                .collect(),
        }
    }

    /// The type of local `pat` as the method writes it.
    fn local_type(&self, pat: PatId, names: &mut Names<'_, '_>) -> Result<String, &'static str> {
        let ty = match &self.body[pat] {
            Pat::Bind { ty: Some(ty), .. } => Some(self.reader.resolve_type(ty, &self.owner)),
            _ => self.body.stmts().find_map(|(_, stmt)| match stmt {
                Stmt::Local(decls) => decls.iter().find_map(|(p, init)| {
                    (*p == pat)
                        .then(|| init.and_then(|init| expr_type(&self.walk(), init)))
                        .flatten()
                }),
                _ => None,
            }),
        };
        match ty {
            None | Some(TypeRef::Unknown) => Err("java.extract.method.unknown-type"),
            Some(ty) => Ok(names.ty(&ty)),
        }
    }
}

/// How code at the piece leaves it other than by its end: `return`, or `break`, `continue`
/// or `yield` to something around it.
fn leaves(piece: &Piece<'_>) -> Option<&'static str> {
    for node in piece.nodes() {
        // What a lambda in the piece does stays in the lambda.
        let in_lambda = || {
            node.ancestors()
                .take_while(|a| piece.inside(a.text_range()))
                .any(|a| matches!(a.kind(), LAMBDA_EXPR | CLASS_BODY))
        };
        match node.kind() {
            RETURN_STMT if !in_lambda() => return Some("java.extract.method.returns"),
            CONSTRUCTOR_CALL => return Some("java.extract.method.constructor-call"),
            BREAK_STMT | CONTINUE_STMT | YIELD_STMT if !in_lambda() => {
                let label = node
                    .children_with_tokens()
                    .find_map(|t| t.into_token().filter(|t| t.kind() == IDENT))
                    .map(|t| t.text().to_string());
                let target = node
                    .ancestors()
                    .skip(1)
                    .find(|a| match (&label, node.kind()) {
                        (Some(label), _) => {
                            a.kind() == LABELED_STMT
                                && a.children_with_tokens()
                                    .find_map(|t| t.into_token().filter(|t| t.kind() == IDENT))
                                    .is_some_and(|t| t.text() == label)
                        }
                        (None, YIELD_STMT) => a.kind() == SWITCH_EXPR,
                        (None, BREAK_STMT) => matches!(
                            a.kind(),
                            WHILE_STMT | DO_STMT | FOR_STMT | FOR_EACH_STMT | SWITCH_STMT
                        ),
                        (None, _) => {
                            matches!(a.kind(), WHILE_STMT | DO_STMT | FOR_STMT | FOR_EACH_STMT)
                        }
                    });
                if !target.is_some_and(|t| piece.inside(t.text_range())) {
                    return Some("java.extract.method.jumps");
                }
            }
            _ => {}
        }
    }
    None
}

/// What the method takes and gives back.
fn plan(piece: &Piece<'_>) -> Result<Plan, &'static str> {
    if let Some(problem) = leaves(piece) {
        return Err(problem);
    }
    let mut names = Names::new(&piece.reader, &piece.owner);
    let returns = match &piece.expr {
        Some(expr) => {
            let id = piece.map.expr_of(expr).ok_or("java.extract.nothing")?;
            match expr_type(&piece.walk(), id) {
                Some(TypeRef::Primitive(Primitive::Void)) => {
                    let statement = super::outermost_parens(expr)
                        .parent()
                        .is_some_and(|p| p.kind() == EXPR_STMT);
                    if !statement {
                        return Err("java.extract.void");
                    }
                    "void".to_string()
                }
                None | Some(TypeRef::Unknown) => return Err("java.extract.unknown-type"),
                Some(ty) => names.ty(&ty),
            }
        }
        None => "void".to_string(),
    };
    // Each use of a local: where, and whether it only stores into it.
    let mut stores: HashMap<ExprId, bool> = HashMap::new();
    for (_, expr) in piece.body.exprs() {
        match expr {
            Expr::Assign { op, target, .. } => {
                stores.insert(*target, op == "=");
            }
            Expr::Unary { op, expr, .. } if op == "++" || op == "--" => {
                stores.insert(*expr, false);
            }
            _ => {}
        }
    }
    struct Use {
        at: TextRange,
        /// Stores without reading.
        store_only: bool,
        writes: bool,
    }
    let mut uses: HashMap<PatId, Vec<Use>> = HashMap::new();
    for (id, expr) in piece.body.exprs() {
        if !matches!(expr, Expr::Name(_)) {
            continue;
        }
        let Some(NameRef::Local(pat)) = piece.names.name(id) else {
            continue;
        };
        let Some((_, at)) = piece.map.expr_syntax(id) else {
            continue;
        };
        uses.entry(pat).or_default().push(Use {
            at,
            store_only: stores.get(&id) == Some(&true),
            writes: stores.contains_key(&id),
        });
    }
    let declared_in = |pat: PatId| {
        piece
            .map
            .pat_syntax(pat)
            .is_some_and(|(_, at)| piece.inside(at))
    };
    let looped = piece
        .owner
        .descendants()
        .filter(|n| matches!(n.kind(), WHILE_STMT | DO_STMT | FOR_STMT | FOR_EACH_STMT))
        .find(|n| n.text_range().contains_range(piece.range) && n.text_range() != piece.range);
    let read_after = |list: &[Use]| {
        list.iter().any(|u| {
            !u.store_only
                && !piece.inside(u.at)
                && (u.at.start() >= piece.range.end()
                    || looped
                        .as_ref()
                        .is_some_and(|l| l.text_range().contains_range(u.at)))
        })
    };
    let mut parameters: Vec<(TextRange, PatId)> = Vec::new();
    let mut locals = Vec::new();
    let mut outputs = Vec::new();
    for (pat, list) in &uses {
        let inner: Vec<&Use> = list.iter().filter(|u| piece.inside(u.at)).collect();
        if declared_in(*pat) {
            if list.iter().any(|u| !piece.inside(u.at)) {
                outputs.push((*pat, true));
            }
            continue;
        }
        let Some(first) = inner.iter().map(|u| u.at).min_by_key(|at| at.start()) else {
            continue;
        };
        if inner.iter().any(|u| !u.store_only) {
            parameters.push((first, *pat));
        } else {
            locals.push(*pat);
        }
        if inner.iter().any(|u| u.writes) && read_after(list) {
            outputs.push((*pat, false));
        }
    }
    if outputs.len() > 1 {
        return Err("java.extract.method.many-outputs");
    }
    if !outputs.is_empty() && piece.expr.is_some() {
        return Err("java.extract.method.many-outputs");
    }
    parameters.sort_by_key(|(at, _)| at.start());
    let name_of = |pat: PatId| match &piece.body[pat] {
        Pat::Bind {
            name: Some(name), ..
        } => Some(name.clone()),
        _ => None,
    };
    let mut typed = |pat: PatId| -> Result<(String, String), &'static str> {
        let name = name_of(pat).ok_or("java.extract.nothing")?;
        Ok((name, piece.local_type(pat, &mut names)?))
    };
    let parameters = parameters
        .into_iter()
        .map(|(_, pat)| typed(pat))
        .collect::<Result<Vec<_>, _>>()?;
    let mut locals = locals
        .into_iter()
        .map(&mut typed)
        .collect::<Result<Vec<_>, _>>()?;
    locals.sort();
    let output = match outputs.first() {
        Some((pat, declared)) => {
            let (name, ty) = typed(*pat)?;
            Some(if *declared {
                Output::Declared { name, ty }
            } else {
                Output::Assigned { name, ty }
            })
        }
        None => None,
    };
    let returns = match &output {
        Some(Output::Declared { ty, .. } | Output::Assigned { ty, .. }) => ty.clone(),
        None => returns,
    };
    Ok(Plan {
        returns,
        imports: names.imports(),
        parameters,
        locals,
        output,
    })
}

/// A method name the class does not have yet: `base`, else `base` with a number.
fn free_name(piece: &Piece<'_>, base: &str) -> String {
    let Some(class) = piece
        .reader
        .enclosing_classes(&piece.owner)
        .into_iter()
        .next()
    else {
        return base.to_string();
    };
    let taken = |name: &str| !piece.reader.members.methods(&class, name).is_empty();
    if !taken(base) {
        return base.to_string();
    }
    (1..)
        .map(|n| format!("{base}{n}"))
        .find(|n| !taken(n))
        .unwrap_or_else(|| base.to_string())
}

/// Where the method goes (after the member holding the piece) and its text.
fn method_text(
    piece: &Piece<'_>,
    plan: &Plan,
    name: &str,
) -> Result<(usize, String), &'static str> {
    let text = &piece.reader.file.text;
    let body = piece
        .owner
        .ancestors()
        .find(|n| matches!(n.kind(), CLASS_BODY | ENUM_BODY))
        .ok_or("java.extract.no-class")?;
    let member = piece
        .owner
        .ancestors()
        .find(|n| n.parent().as_ref() == Some(&body))
        .ok_or("java.extract.no-class")?;
    let indent = member_indent(text, &body, &member);
    let unit = indent_unit(text, &indent);
    let inner_indent = format!("{indent}{unit}");
    let mut lines: Vec<String> = Vec::new();
    for (name, ty) in &plan.locals {
        lines.push(format!("{inner_indent}{ty} {name};"));
    }
    match &piece.expr {
        Some(expr) => {
            let written = expr.text().to_string();
            let written = reindent(
                &written,
                line_indent(text, usize::from(expr.text_range().start())),
                &inner_indent,
                false,
            );
            if plan.returns == "void" {
                lines.push(format!("{inner_indent}{written};"));
            } else {
                lines.push(format!("{inner_indent}return {written};"));
            }
        }
        None => {
            let start = usize::from(piece.range.start());
            let written = &text[start..usize::from(piece.range.end())];
            let first_indent = line_indent(text, start);
            lines.push(reindent(written, first_indent, &inner_indent, true));
            if let Some(Output::Declared { name, .. } | Output::Assigned { name, .. }) =
                &plan.output
            {
                lines.push(format!("{inner_indent}return {name};"));
            }
        }
    }
    let static_word = if static_context(piece) { "static " } else { "" };
    let type_params = type_params_used(piece, plan);
    let throws = piece
        .owner
        .children()
        .find(|c| c.kind() == THROWS_CLAUSE)
        .map(|t| format!(" {}", one_line(&t.text().to_string())))
        .unwrap_or_default();
    let parameters: Vec<String> = plan
        .parameters
        .iter()
        .map(|(name, ty)| format!("{ty} {name}"))
        .collect();
    let method = format!(
        "\n\n{indent}private {static_word}{type_params}{} {name}({}){throws} {{\n{}\n{indent}}}",
        plan.returns,
        parameters.join(", "),
        lines.join("\n"),
    );
    let end = crate::trimmed(&member).map_or(usize::from(member.text_range().end()), |r| {
        usize::from(r.end())
    });
    Ok((end, method))
}

/// Whether the piece is in a static method, initializer or field, or in an interface's
/// static code.
fn static_context(piece: &Piece<'_>) -> bool {
    is_static(&piece.owner)
}

/// The type parameters of the method around the piece that the new method's types name,
/// written `<T> ` (or nothing).
fn type_params_used(piece: &Piece<'_>, plan: &Plan) -> String {
    let Some(params) = piece.owner.children().find(|c| c.kind() == TYPE_PARAMS) else {
        return String::new();
    };
    let types: Vec<&str> = plan
        .parameters
        .iter()
        .chain(&plan.locals)
        .map(|(_, ty)| ty.as_str())
        .chain(std::iter::once(plan.returns.as_str()))
        .collect();
    let used: Vec<String> = params
        .children()
        .filter(|p| p.kind() == TYPE_PARAM)
        .filter(|p| {
            let name = p
                .children()
                .find(|c| c.kind() == NAME)
                .map(|n| n.text().to_string())
                .unwrap_or_default();
            types.iter().any(|ty| {
                ty.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
                    .any(|word| word == name)
            })
        })
        .map(|p| one_line(&p.text().to_string()))
        .collect();
    if used.is_empty() {
        String::new()
    } else {
        format!("<{}> ", used.join(", "))
    }
}

/// One level of indent in `text`: what `indent` (a member's) adds to its class, else four
/// spaces, a tab where the file indents with tabs.
pub(in crate::navigate) fn indent_unit(text: &str, indent: &str) -> String {
    if indent.starts_with('\t') || (indent.is_empty() && text.contains("\n\t")) {
        return "\t".to_string();
    }
    let unit = text
        .lines()
        .find_map(|line| {
            let spaces = line.len() - line.trim_start_matches(' ').len();
            (spaces > 0 && !line.trim().is_empty()).then_some(spaces)
        })
        .unwrap_or(4)
        .min(8);
    " ".repeat(unit)
}

/// `written`, whose first line starts at indent `from`, at indent `to`: every line loses
/// `from` and gains `to` (the first line too when `first`).
pub(in crate::navigate) fn reindent(written: &str, from: &str, to: &str, first: bool) -> String {
    written
        .split('\n')
        .enumerate()
        .map(|(index, line)| {
            if index == 0 {
                return if first {
                    format!("{to}{line}")
                } else {
                    line.to_string()
                };
            }
            if line.trim().is_empty() {
                return String::new();
            }
            let rest = line.strip_prefix(from).unwrap_or_else(|| line.trim_start());
            format!("{to}{rest}")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
#[path = "extract_method_test.rs"]
mod tests;
