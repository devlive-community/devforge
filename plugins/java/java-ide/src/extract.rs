//! Extract: an expression into a local variable, a constant, a field or a parameter.
//!
//! The expression is the one selected or, with nothing selected, one of those around the
//! cursor (each offered to choose from). The same expression written elsewhere in the body
//! (token for token) can be replaced too. A variable is declared before the statement that
//! holds every replaced occurrence, in the block of that statement; a constant or a field among
//! the class's fields; a parameter last among the method's (before a varargs parameter), each
//! caller then passing the expression, its uses of the method's parameters written with the
//! caller's arguments.

use std::collections::HashSet;

use devforge_java_hir::{Body, BodySourceMap, Expr, ExprId, PatId};
use devforge_java_resolve::{BodyNames, ClassPath, FieldLookup, NameRef, is_body_owner};
use devforge_java_stubs::{Modifiers, Primitive, TypeRef};
use devforge_java_syntax::kinds::{
    self, ANNOTATION, ARGUMENTS, ARRAY_INIT, ASSIGN_EXPR, BLOCK, BLOCK_COMMENT, CLASS_BODY,
    CONSTRUCTOR_CALL, CONSTRUCTOR_DECL, DO_STMT, DOC_COMMENT, DOT3, ENUM_BODY, EXPR_STMT,
    FIELD_DECL, FOR_STMT, IDENT, INTERFACE_DECL, L_CURLY, L_PAREN, LAMBDA_EXPR, LINE_COMMENT,
    LOCAL_VAR_DECL, METHOD_CALL, METHOD_DECL, METHOD_REF, MODIFIERS, NAME, NEW_EXPR, PARAM,
    PARAM_LIST, PAREN_EXPR, POSTFIX_EXPR, PREFIX_EXPR, R_PAREN, SEMICOLON, STATIC_KW, SUPER_EXPR,
    SWITCH_GROUP, SWITCH_LABEL, SWITCH_RULE, WHILE_STMT, WHITESPACE,
};
use devforge_syntax::{NodeOrToken, SyntaxNode, SyntaxToken, TextRange, TextSize};

use super::complete::expected::expr_type;
use super::complete::import_edits;
use super::generate::Names;
use super::rename::valid;
use super::{Place, Project, Reader, Rename, RenameConflict, RenameEdit, SourceFile, Walk, place};

/// What an expression is extracted into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtractKind {
    Variable,
    Constant,
    Field,
    Parameter,
    Method,
}

impl ExtractKind {
    /// The kind a word names: `variable`, `constant`, `field` or `parameter`.
    pub fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "variable" => Self::Variable,
            "constant" => Self::Constant,
            "field" => Self::Field,
            "parameter" => Self::Parameter,
            "method" => Self::Method,
            _ => return None,
        })
    }
}

/// An expression around the cursor that can be extracted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractChoice {
    pub start: usize,
    pub end: usize,
    /// The expression as written, on one line.
    pub text: String,
}

/// The expression an extraction takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractTarget {
    pub start: usize,
    pub end: usize,
    /// Its type as the declaration writes it (`var` where it is not known).
    pub type_name: String,
    /// Names to offer, the best first; free where it is declared.
    pub names: Vec<String>,
    /// How many times the body writes it, this one included.
    pub occurrences: usize,
    /// A method's parameters as it declares them (`int count`); none for the other kinds.
    pub parameters: Vec<String>,
}

/// What an extraction at a selection can do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Extracting {
    /// Nothing selected and more than one expression around the cursor: the innermost first.
    Choose(Vec<ExtractChoice>),
    Target(ExtractTarget),
    /// Why it cannot: a message key of the plugin.
    Problem(&'static str),
    Nothing,
}

/// The expression extracted and what is known of it.
struct Subject<'a> {
    /// What is replaced: the expression with any parentheses around it.
    node: SyntaxNode,
    /// The expression without them.
    inner: SyntaxNode,
    owner: SyntaxNode,
    body: Body,
    map: BodySourceMap,
    names: BodyNames,
    reader: Reader<'a>,
}

impl Subject<'_> {
    fn walk(&self) -> Walk<'_, '_> {
        Walk {
            reader: &self.reader,
            owner: &self.owner,
            body: &self.body,
            map: &self.map,
            names: &self.names,
        }
    }

    fn expr(&self) -> Option<ExprId> {
        self.map.expr_of(&self.inner)
    }

    fn ty(&self) -> Option<TypeRef> {
        expr_type(&self.walk(), self.expr()?)
    }

    fn text(&self) -> String {
        self.inner.text().to_string().trim().to_string()
    }

    /// The expressions of the body inside `node`, `node`'s own included.
    fn exprs_in(&self, node: &SyntaxNode) -> Vec<ExprId> {
        node.descendants()
            .filter_map(|n| self.map.expr_of(&n))
            .collect()
    }

    /// The variables of the body the expression reads that are declared outside it.
    fn locals(&self) -> Vec<PatId> {
        let range = self.inner.text_range();
        let mut found = Vec::new();
        for id in self.exprs_in(&self.inner) {
            if let Some(NameRef::Local(pat)) = self.names.name(id) {
                let inside = self
                    .map
                    .pat_syntax(pat)
                    .is_some_and(|(_, at)| range.contains_range(at));
                if !inside && !found.contains(&pat) {
                    found.push(pat);
                }
            }
        }
        found
    }

    /// Whether the expression needs an instance of the class around it: `this`, `super`, or
    /// a field or method of it that is not static.
    fn uses_instance(&self) -> bool {
        let reader = &self.reader;
        self.exprs_in(&self.inner).into_iter().any(|id| {
            let Some(node) = self.walk().node(id) else {
                return false;
            };
            match &self.body[id] {
                Expr::This { .. } | Expr::Super { .. } => true,
                Expr::Name(name) => {
                    if matches!(self.names.name(id), Some(NameRef::Local(_))) {
                        return false;
                    }
                    reader.enclosing_classes(&node).iter().any(|class| {
                        matches!(reader.members.field(class, name),
                            FieldLookup::Found(_, field) if !field.modifiers.has(Modifiers::STATIC))
                    })
                }
                Expr::Call {
                    receiver: None,
                    name,
                    ..
                } => reader.enclosing_classes(&node).iter().any(|class| {
                    reader
                        .members
                        .methods(class, name)
                        .iter()
                        .any(|(_, method)| !method.modifiers.has(Modifiers::STATIC))
                }),
                _ => false,
            }
        })
    }

    /// Whether the expression calls or makes something: its value may differ from one
    /// evaluation to the next.
    fn calls(&self) -> bool {
        self.exprs_in(&self.inner).into_iter().any(|id| {
            matches!(
                &self.body[id],
                Expr::Call { .. } | Expr::New { .. } | Expr::NewArray { .. } | Expr::Assign { .. }
            ) || matches!(&self.body[id], Expr::Unary { op, .. } if op == "++" || op == "--")
        })
    }

    /// Every place the body writes the expression (the one asked about among them), by
    /// what is replaced, in order.
    fn occurrences(&self) -> Vec<SyntaxNode> {
        let wanted = tokens(&self.inner);
        let mut found: Vec<SyntaxNode> = self
            .owner
            .descendants()
            .filter(|n| n.kind() != PAREN_EXPR && self.map.expr_of(n).is_some())
            .filter(|n| n.kind() == self.inner.kind() && tokens(n) == wanted)
            .filter(extractable)
            .map(|n| outermost_parens(&n))
            .collect();
        if !found.contains(&self.node) {
            found.push(self.node.clone());
        }
        found.sort_by_key(|n| n.text_range().start());
        found.dedup();
        found
    }
}

impl Project {
    /// What extracting into `kind` can take at the selection `start..end` (bytes) of `file`,
    /// which may be newer than the project's copy of it.
    pub fn prepare_extract(
        &self,
        file: &SourceFile,
        kind: ExtractKind,
        start: usize,
        end: usize,
    ) -> Extracting {
        if kind == ExtractKind::Method {
            return self.as_of(file, |project| project.prepare_method(file, start, end));
        }
        self.as_of(file, |project| {
            let reader = Reader::new(project, file);
            let node = match selected(file, start, end) {
                Selected::One(node) => node,
                Selected::Many(nodes) => {
                    return Extracting::Choose(
                        nodes
                            .iter()
                            .map(|n| {
                                let range = n.text_range();
                                ExtractChoice {
                                    start: range.start().into(),
                                    end: range.end().into(),
                                    text: one_line(&n.text().to_string()),
                                }
                            })
                            .collect(),
                    );
                }
                Selected::Problem(problem) => return Extracting::Problem(problem),
                Selected::Nothing => return Extracting::Nothing,
            };
            let Some(subject) = subject(reader, node) else {
                return Extracting::Nothing;
            };
            match project.check(&subject, kind) {
                Err(problem) => Extracting::Problem(problem),
                Ok(type_name) => {
                    let range = subject.node.text_range();
                    Extracting::Target(ExtractTarget {
                        start: range.start().into(),
                        end: range.end().into(),
                        names: project.names_for(&subject, kind),
                        type_name,
                        occurrences: subject.occurrences().len(),
                        parameters: Vec::new(),
                    })
                }
            }
        })
    }

    /// The edits that extract the expression at `start..end` into `kind` named `name`,
    /// replacing every occurrence when `all`; `Err` with a message key when it cannot.
    pub fn extract(
        &self,
        file: &SourceFile,
        kind: ExtractKind,
        start: usize,
        end: usize,
        name: &str,
        all: bool,
    ) -> Result<Rename, &'static str> {
        if kind == ExtractKind::Method {
            return self.as_of(file, |project| {
                project.extract_method(file, start, end, name)
            });
        }
        self.as_of(file, |project| {
            let reader = Reader::new(project, file);
            let node = match selected(file, start, end) {
                Selected::One(node) => node,
                Selected::Many(_) | Selected::Nothing => return Err("java.extract.nothing"),
                Selected::Problem(problem) => return Err(problem),
            };
            let subject = subject(reader, node).ok_or("java.extract.nothing")?;
            let (type_name, imports) = project.typed(&subject, kind)?;
            if !valid(name, false) {
                return Err("java.extract.invalid-name");
            }
            let occurrences = if all {
                subject.occurrences()
            } else {
                vec![subject.node.clone()]
            };
            let mut out = Extraction {
                file,
                edits: Vec::new(),
                conflicts: Vec::new(),
            };
            match kind {
                ExtractKind::Variable => {
                    out.variable(&subject, &occurrences, &type_name, name)?;
                }
                ExtractKind::Constant | ExtractKind::Field => {
                    project.member(&subject, kind, &occurrences, &type_name, name, &mut out)?;
                }
                ExtractKind::Parameter => {
                    project.parameter(&subject, &occurrences, &type_name, name, &mut out)?;
                }
                ExtractKind::Method => return Err("java.extract.nothing"),
            }
            out.import(&imports);
            Ok(out.finish())
        })
    }

    /// Whether the subject can be extracted into `kind`: the type its declaration writes, or
    /// why not.
    fn check(&self, subject: &Subject<'_>, kind: ExtractKind) -> Result<String, &'static str> {
        self.typed(subject, kind).map(|(text, _)| text)
    }

    /// What [`Self::check`] answers, with the classes the type needs imported.
    fn typed(
        &self,
        subject: &Subject<'_>,
        kind: ExtractKind,
    ) -> Result<(String, Vec<String>), &'static str> {
        let ty = subject.ty();
        if matches!(ty, Some(TypeRef::Primitive(Primitive::Void))) {
            return Err("java.extract.void");
        }
        let untyped = matches!(subject.inner.kind(), LAMBDA_EXPR | METHOD_REF)
            || matches!(
                subject.walk().body[subject.expr().ok_or("java.extract.nothing")?],
                Expr::Literal {
                    kind: devforge_java_hir::LiteralKind::Null,
                    ..
                }
            );
        let locals = subject.locals();
        match kind {
            ExtractKind::Method => return Err("java.extract.nothing"),
            ExtractKind::Variable => {
                if statement_of(&subject.node).is_none() {
                    return Err("java.extract.not-in-code");
                }
            }
            ExtractKind::Constant => {
                if !locals.is_empty() {
                    return Err("java.extract.constant.uses-locals");
                }
                if subject.uses_instance() {
                    return Err("java.extract.constant.uses-instance");
                }
                class_body(&subject.node).ok_or("java.extract.no-class")?;
            }
            ExtractKind::Field => {
                let body = class_body(&subject.node).ok_or("java.extract.no-class")?;
                if body.parent().is_some_and(|p| p.kind() == INTERFACE_DECL) {
                    return Err("java.extract.field.interface");
                }
                if !locals.is_empty() && statement_of(&subject.node).is_none() {
                    return Err("java.extract.not-in-code");
                }
            }
            ExtractKind::Parameter => {
                match subject.owner.kind() {
                    METHOD_DECL => {}
                    CONSTRUCTOR_DECL => return Err("java.extract.parameter.constructor"),
                    _ => return Err("java.extract.parameter.not-in-method"),
                }
                if overrides(&subject.owner) || self.overridden(subject) {
                    return Err("java.extract.parameter.overrides");
                }
                if locals.iter().any(|pat| !subject.body.params.contains(pat)) {
                    return Err("java.extract.parameter.uses-locals");
                }
            }
        }
        match ty {
            Some(TypeRef::Unknown) | None if untyped || kind != ExtractKind::Variable => {
                Err("java.extract.unknown-type")
            }
            Some(TypeRef::Unknown) | None => Ok(("var".to_string(), Vec::new())),
            Some(ty) => {
                let mut names = Names::new(&subject.reader, &subject.node);
                let text = names.ty(&ty);
                Ok((text, names.imports()))
            }
        }
    }

    /// Whether a method of the sources overrides the subject's method.
    fn overridden(&self, subject: &Subject<'_>) -> bool {
        let Some(name) = name_token(&subject.owner) else {
            return false;
        };
        !self
            .implementations(subject.reader.file, usize::from(name.text_range().start()))
            .is_empty()
    }

    /// Names to offer for the subject in `kind`, free where they are declared.
    fn names_for(&self, subject: &Subject<'_>, kind: ExtractKind) -> Vec<String> {
        let ty = subject.ty();
        let mut names = suggestions(ty.as_ref(), &subject.text());
        if kind == ExtractKind::Constant {
            names = names.iter().map(|n| constant_name(n)).collect();
        }
        let taken = self.taken(subject, kind);
        names
            .into_iter()
            .map(|name| {
                if !taken.contains(&name) {
                    return name;
                }
                (1..)
                    .map(|n| format!("{name}{n}"))
                    .find(|n| !taken.contains(n))
                    .unwrap_or(name)
            })
            .fold(Vec::new(), |mut list, name| {
                if !list.contains(&name) {
                    list.push(name);
                }
                list
            })
    }

    /// The names already declared where `kind` declares one.
    fn taken(&self, subject: &Subject<'_>, kind: ExtractKind) -> HashSet<String> {
        let mut taken: HashSet<String> = subject
            .body
            .pats()
            .filter_map(|(_, pat)| match pat {
                devforge_java_hir::Pat::Bind {
                    name: Some(name), ..
                } => Some(name.clone()),
                _ => None,
            })
            .collect();
        if matches!(kind, ExtractKind::Constant | ExtractKind::Field) {
            taken.extend(self.fields_of(subject));
        }
        taken
    }

    /// The names of the fields of the class the subject is in, its own and inherited.
    fn fields_of(&self, subject: &Subject<'_>) -> Vec<String> {
        let Some(class) = subject
            .reader
            .enclosing_classes(&subject.node)
            .into_iter()
            .next()
        else {
            return Vec::new();
        };
        let mut names = Vec::new();
        let mut seen = HashSet::new();
        for owner in std::iter::once(class.clone()).chain(subject.reader.members.ancestors(&class))
        {
            if !seen.insert(owner.clone()) {
                continue;
            }
            if let Some(info) = self.classes.class(&owner) {
                names.extend(info.fields.iter().map(|f| f.name.clone()));
            }
        }
        names
    }

    /// A constant or a field: declared among the class's fields; a field read from what only
    /// the code there has is set just before it.
    fn member(
        &self,
        subject: &Subject<'_>,
        kind: ExtractKind,
        occurrences: &[SyntaxNode],
        type_name: &str,
        name: &str,
        out: &mut Extraction<'_>,
    ) -> Result<(), &'static str> {
        if self.fields_of(subject).iter().any(|f| f == name) {
            let class = subject
                .reader
                .enclosing_classes(&subject.node)
                .into_iter()
                .next()
                .unwrap_or_default();
            out.conflicts.push(error(
                "java.extract.field-exists",
                vec![("name", name.to_string())],
                subject.reader.project.field_place(&class, name),
            ));
        }
        let body = class_body(&subject.node).ok_or("java.extract.no-class")?;
        let interface = body.parent().is_some_and(|p| p.kind() == INTERFACE_DECL);
        let in_static = is_static(&subject.owner);
        let text = subject.text();
        let at_declaration = kind == ExtractKind::Constant
            || statement_of(&subject.node).is_none()
            || (subject.locals().is_empty() && !subject.uses_instance() && !subject.calls());
        let declaration = match (kind, interface) {
            (ExtractKind::Constant, true) => format!("{type_name} {name} = {text};"),
            (ExtractKind::Constant, false) => {
                format!("private static final {type_name} {name} = {text};")
            }
            _ => {
                let static_word = if in_static { "static " } else { "" };
                if at_declaration {
                    format!("private {static_word}final {type_name} {name} = {text};")
                } else {
                    format!("private {static_word}{type_name} {name};")
                }
            }
        };
        out.declare_member(&body, &subject.node, &declaration)?;
        if !at_declaration {
            let first = occurrences.first().ok_or("java.extract.nothing")?;
            let (anchor, replaced) = out.anchor(occurrences, first)?;
            let assignment = format!("{name} = {text};");
            match replaced {
                Some(statement) => {
                    let range = statement.text_range();
                    let file = out.file;
                    out.edit(file, range.start().into(), range.end().into(), assignment);
                    return Ok(());
                }
                None => out.insert_statement(&anchor, &assignment),
            }
        }
        for occurrence in occurrences {
            out.replace(occurrence, name);
        }
        Ok(())
    }

    /// A parameter: last of the method's (before a varargs one), each call passing the
    /// expression.
    fn parameter(
        &self,
        subject: &Subject<'_>,
        occurrences: &[SyntaxNode],
        type_name: &str,
        name: &str,
        out: &mut Extraction<'_>,
    ) -> Result<(), &'static str> {
        if self.taken(subject, ExtractKind::Parameter).contains(name) {
            out.conflicts.push(error(
                "java.extract.variable-exists",
                vec![("name", name.to_string())],
                None,
            ));
        }
        let method = &subject.owner;
        let list = method
            .children()
            .find(|c| c.kind() == PARAM_LIST)
            .ok_or("java.extract.nothing")?;
        let params: Vec<SyntaxNode> = list.children().filter(|c| c.kind() == PARAM).collect();
        let varargs = params
            .last()
            .is_some_and(|p| p.children_with_tokens().any(|t| t.kind() == DOT3));
        let index = if varargs {
            params.len() - 1
        } else {
            params.len()
        };
        let declared = format!("{type_name} {name}");
        let file = subject.reader.file;
        out.insert_at_list(&list, &params, index, &declared, file);
        for occurrence in occurrences {
            out.replace(occurrence, name);
        }
        // What each caller passes: the expression, the method's parameters as its arguments.
        let param_names: Vec<(PatId, usize)> = subject
            .locals()
            .into_iter()
            .filter_map(|pat| Some((pat, subject.body.params.iter().position(|p| *p == pat)?)))
            .collect();
        let instance = subject.uses_instance();
        let token = name_token(method).ok_or("java.extract.nothing")?;
        let usages = self.usages_in(file, usize::from(token.text_range().start()));
        let class = subject.reader.enclosing_classes(method).into_iter().next();
        for usage in usages {
            let source: &SourceFile = if usage.path == file.path {
                file
            } else {
                match self.file(&usage.path) {
                    Some(source) => source,
                    None => continue,
                }
            };
            if usage.path == file.path && usage.start == usize::from(token.text_range().start()) {
                continue;
            }
            let Some(ident) = source
                .root
                .token_at_offset(TextSize::from(usage.start as u32))
                .right_biased()
                .filter(|t| t.kind() == IDENT)
            else {
                continue;
            };
            let Some(call) = ident.parent().parent() else {
                continue;
            };
            match call.kind() {
                METHOD_CALL => {}
                METHOD_REF => {
                    out.conflicts.push(error(
                        "java.extract.parameter.reference",
                        Vec::new(),
                        Some(usage.clone()),
                    ));
                    continue;
                }
                _ => continue,
            }
            let Some(arguments) = call.children().find(|c| c.kind() == ARGUMENTS) else {
                continue;
            };
            let args: Vec<SyntaxNode> = arguments.children().collect();
            let mut passed = String::new();
            let mut missing = false;
            let inner_start = usize::from(subject.inner.text_range().start());
            let mut last = inner_start;
            let mut swaps: Vec<(usize, usize, String)> = Vec::new();
            for id in subject.exprs_in(&subject.inner) {
                let Some(NameRef::Local(pat)) = subject.names.name(id) else {
                    continue;
                };
                let Some((_, at)) = param_names.iter().find(|(p, _)| *p == pat) else {
                    continue;
                };
                let Some(range) = subject.map.expr_syntax(id).map(|(_, r)| r) else {
                    continue;
                };
                match args.get(*at) {
                    Some(arg) => {
                        let written = arg.text().to_string().trim().to_string();
                        let simple = matches!(
                            arg.kind(),
                            kinds::NAME_EXPR
                                | kinds::LITERAL
                                | METHOD_CALL
                                | kinds::FIELD_ACCESS
                                | kinds::THIS_EXPR
                                | PAREN_EXPR
                        );
                        let written = if simple {
                            written
                        } else {
                            format!("({written})")
                        };
                        swaps.push((range.start().into(), range.end().into(), written));
                    }
                    None => missing = true,
                }
            }
            if missing {
                out.conflicts.push(error(
                    "java.extract.parameter.arguments",
                    Vec::new(),
                    Some(usage.clone()),
                ));
                continue;
            }
            swaps.sort_by_key(|s| s.0);
            let whole = &file.text;
            for (start, end, text) in swaps {
                passed.push_str(&whole[last..start]);
                passed.push_str(&text);
                last = end;
            }
            passed.push_str(&whole[last..usize::from(subject.inner.text_range().end())]);
            let passed = passed.trim().to_string();
            let qualified = call
                .children()
                .next()
                .is_some_and(|first| first.kind() != NAME && first.kind() != kinds::THIS_EXPR);
            let elsewhere = class.as_ref().is_some_and(|class| {
                let reader = Reader::new(self, source);
                !reader.enclosing_classes(&call).contains(class)
            });
            if instance && (qualified || elsewhere) {
                out.conflicts.push(warning(
                    "java.extract.parameter.context",
                    Vec::new(),
                    Some(usage.clone()),
                ));
            }
            out.insert_argument(source, &arguments, &args, index, &passed);
        }
        Ok(())
    }
}

/// The edits made so far.
struct Extraction<'f> {
    file: &'f SourceFile,
    edits: Vec<RenameEdit>,
    conflicts: Vec<RenameConflict>,
}

impl Extraction<'_> {
    fn edit(&mut self, file: &SourceFile, start: usize, end: usize, text: String) {
        self.edits.push(RenameEdit {
            path: file.path.clone(),
            start,
            end,
            old: file.text[start..end].to_string(),
            text,
            category: "code",
        });
    }

    /// Imports of the classes `binaries` in the file.
    fn import(&mut self, binaries: &[String]) {
        let file = self.file;
        for edit in import_edits(&file.root, binaries) {
            self.edit(file, edit.start, edit.end, edit.insert);
        }
    }

    fn replace(&mut self, node: &SyntaxNode, name: &str) {
        let range = node.text_range();
        let file = self.file;
        self.edit(
            file,
            range.start().into(),
            range.end().into(),
            name.to_string(),
        );
    }

    /// A local variable: declared before the statement holding every occurrence.
    fn variable(
        &mut self,
        subject: &Subject<'_>,
        occurrences: &[SyntaxNode],
        type_name: &str,
        name: &str,
    ) -> Result<(), &'static str> {
        let bound = subject.body.pats().any(|(_, pat)| {
            matches!(pat, devforge_java_hir::Pat::Bind { name: Some(n), .. } if n == name)
        });
        if bound {
            self.conflicts.push(error(
                "java.extract.variable-exists",
                vec![("name", name.to_string())],
                None,
            ));
        }
        let first = occurrences.first().ok_or("java.extract.nothing")?;
        let (anchor, replaced) = self.anchor(occurrences, first)?;
        let declaration = format!("{type_name} {name} = {};", subject.text());
        // A statement that is only the expression becomes the declaration.
        if let Some(statement) = &replaced {
            let range = statement.text_range();
            let file = self.file;
            self.edit(file, range.start().into(), range.end().into(), declaration);
            for occurrence in occurrences
                .iter()
                .filter(|o| !statement.text_range().contains_range(o.text_range()))
            {
                self.replace(occurrence, name);
            }
            return Ok(());
        }
        self.insert_statement(&anchor, &declaration);
        for occurrence in occurrences {
            self.replace(occurrence, name);
        }
        Ok(())
    }

    /// The statement before which what holds every occurrence goes, and the statement that is
    /// only the expression (`f();` of `f()`) when there is one occurrence and it is that.
    fn anchor(
        &mut self,
        occurrences: &[SyntaxNode],
        first: &SyntaxNode,
    ) -> Result<(SyntaxNode, Option<SyntaxNode>), &'static str> {
        let anchor = first
            .ancestors()
            .skip(1)
            .take_while(|n| !is_body_owner(n))
            .filter(|n| {
                n.parent()
                    .is_some_and(|p| matches!(p.kind(), BLOCK | SWITCH_GROUP))
            })
            .filter(|n| n.kind() != SWITCH_LABEL)
            .find(|statement| {
                let container = statement.parent().map(|p| p.text_range());
                occurrences
                    .iter()
                    .all(|o| container.is_some_and(|c| c.contains_range(o.text_range())))
            })
            .ok_or("java.extract.no-block")?;
        // Nothing in between that runs the expression elsewhere or more than once.
        let mut child = first.clone();
        for ancestor in first.ancestors().skip(1) {
            match ancestor.kind() {
                LAMBDA_EXPR => return Err("java.extract.in-lambda"),
                SWITCH_RULE if child.kind() != BLOCK => return Err("java.extract.no-block"),
                WHILE_STMT | DO_STMT | FOR_STMT if in_loop_header(&ancestor, &child) => {
                    self.conflicts.push(warning(
                        "java.extract.evaluated-once",
                        Vec::new(),
                        place(self.file, first.text_range()),
                    ));
                }
                _ => {}
            }
            if ancestor == anchor {
                break;
            }
            child = ancestor;
        }
        let whole = (occurrences.len() == 1
            && anchor.kind() == EXPR_STMT
            && anchor.children().next().as_ref() == Some(first))
        .then(|| anchor.clone());
        Ok((anchor, whole))
    }

    /// `statement` on a line of its own before `anchor`, indented as it is.
    fn insert_statement(&mut self, anchor: &SyntaxNode, statement: &str) {
        let file = self.file;
        let start = usize::from(anchor.text_range().start());
        let indent = line_indent(&file.text, start).to_string();
        let on_own_line = file.text[..start]
            .rsplit('\n')
            .next()
            .is_some_and(|before| before.trim().is_empty());
        let text = if on_own_line {
            format!("{statement}\n{indent}")
        } else {
            format!("{statement} ")
        };
        self.edit(file, start, start, text);
    }

    /// A member's declaration among the fields of `body`: before the field whose initializer
    /// holds `at`, else after the last field before the member holding it, else first.
    fn declare_member(
        &mut self,
        body: &SyntaxNode,
        at: &SyntaxNode,
        declaration: &str,
    ) -> Result<(), &'static str> {
        let file = self.file;
        let text = &file.text;
        let member = at
            .ancestors()
            .find(|n| n.parent().as_ref() == Some(body))
            .ok_or("java.extract.no-class")?;
        let indent = member_indent(text, body, &member);
        if member.kind() == FIELD_DECL {
            let start = usize::from(member.text_range().start());
            self.edit(file, start, start, format!("{declaration}\n{indent}"));
            return Ok(());
        }
        let last_field = body
            .children()
            .filter(|c| c.kind() == FIELD_DECL)
            .take_while(|c| c.text_range().start() < member.text_range().start())
            .last();
        if let Some(field) = last_field {
            let end = usize::from(field.text_range().end());
            self.edit(file, end, end, format!("\n{indent}{declaration}"));
            return Ok(());
        }
        let open = if body.kind() == ENUM_BODY {
            let constants_end = body
                .children_with_tokens()
                .find(|t| t.kind() == SEMICOLON)
                .ok_or("java.extract.enum-constants")?;
            usize::from(constants_end.text_range().end())
        } else {
            body.children_with_tokens()
                .find(|t| t.kind() == L_CURLY)
                .map(|t| usize::from(t.text_range().end()))
                .ok_or("java.extract.no-class")?
        };
        self.edit(file, open, open, format!("\n{indent}{declaration}\n"));
        Ok(())
    }

    /// `declared` as parameter `index` of `list`.
    fn insert_at_list(
        &mut self,
        list: &SyntaxNode,
        params: &[SyntaxNode],
        index: usize,
        declared: &str,
        file: &SourceFile,
    ) {
        match params.get(index) {
            Some(next) => {
                let start = usize::from(next.text_range().start());
                self.edit(file, start, start, format!("{declared}, "));
            }
            None => match params.last() {
                Some(last) => {
                    let end = usize::from(last.text_range().end());
                    self.edit(file, end, end, format!(", {declared}"));
                }
                None => {
                    let open = list
                        .children_with_tokens()
                        .find(|t| t.kind() == L_PAREN)
                        .map_or(usize::from(list.text_range().start()) + 1, |t| {
                            usize::from(t.text_range().end())
                        });
                    self.edit(file, open, open, declared.to_string());
                }
            },
        }
    }

    /// `passed` as argument `index` of a call.
    fn insert_argument(
        &mut self,
        file: &SourceFile,
        arguments: &SyntaxNode,
        args: &[SyntaxNode],
        index: usize,
        passed: &str,
    ) {
        match args.get(index) {
            Some(next) => {
                let start = usize::from(next.text_range().start());
                self.edit(file, start, start, format!("{passed}, "));
            }
            None => match args.last() {
                Some(last) => {
                    let end = usize::from(last.text_range().end());
                    self.edit(file, end, end, format!(", {passed}"));
                }
                None => {
                    let close = arguments
                        .children_with_tokens()
                        .find(|t| t.kind() == R_PAREN)
                        .map_or(usize::from(arguments.text_range().end()), |t| {
                            usize::from(t.text_range().start())
                        });
                    self.edit(file, close, close, passed.to_string());
                }
            },
        }
    }

    /// The edits by file and offset, an insertion and the replacement starting where it is
    /// made as one edit.
    fn finish(mut self) -> Rename {
        self.edits
            .sort_by(|a, b| (&a.path, a.start, a.end).cmp(&(&b.path, b.start, b.end)));
        let mut merged: Vec<RenameEdit> = Vec::new();
        for edit in self.edits {
            match merged.last_mut() {
                Some(last)
                    if last.path == edit.path
                        && last.start == last.end
                        && last.end == edit.start =>
                {
                    last.end = edit.end;
                    last.old = edit.old;
                    last.text.push_str(&edit.text);
                }
                _ => merged.push(edit),
            }
        }
        Rename {
            edits: merged,
            moved: Vec::new(),
            deleted: Vec::new(),
            conflicts: self.conflicts,
        }
    }
}

enum Selected {
    One(SyntaxNode),
    Many(Vec<SyntaxNode>),
    Problem(&'static str),
    Nothing,
}

/// The expression selected at `start..end`, or those around the cursor when nothing is.
fn selected(file: &SourceFile, start: usize, end: usize) -> Selected {
    let text = &file.text;
    let (start, end) = (start.min(text.len()), end.min(text.len()));
    let (start, end) = (start.min(end), start.max(end));
    if start == end {
        return around(&file.root, start);
    }
    let chosen = &text[start..end];
    let start = start + (chosen.len() - chosen.trim_start().len());
    let end = end - (chosen.len() - chosen.trim_end().len());
    let Ok(range) = range(start, end) else {
        return Selected::Nothing;
    };
    let covering = match file.root.covering_element(range) {
        NodeOrToken::Node(node) => node,
        NodeOrToken::Token(token) => token.parent(),
    };
    let found = covering
        .ancestors()
        .take_while(|n| n.text_range() == range || crate::trimmed(n) == Some(range))
        .filter(is_expression)
        .last();
    match found {
        Some(node) if extractable(&node) => Selected::One(outermost_parens(&node)),
        Some(_) => Selected::Problem("java.extract.cannot"),
        None => Selected::Problem("java.extract.not-expression"),
    }
}

fn range(start: usize, end: usize) -> Result<TextRange, std::num::TryFromIntError> {
    Ok(TextRange::new(
        TextSize::from(u32::try_from(start)?),
        TextSize::from(u32::try_from(end)?),
    ))
}

/// The expressions around `offset` that can be extracted, innermost first.
fn around(root: &SyntaxNode, offset: usize) -> Selected {
    let Ok(at) = u32::try_from(offset).map(TextSize::from) else {
        return Selected::Nothing;
    };
    if at > root.text_range().end() {
        return Selected::Nothing;
    }
    let tokens = root.token_at_offset(at);
    let meaningful = |t: &SyntaxToken| {
        !matches!(
            t.kind(),
            WHITESPACE | LINE_COMMENT | BLOCK_COMMENT | DOC_COMMENT | SEMICOLON
        )
    };
    let Some(token) = tokens
        .clone()
        .right_biased()
        .filter(meaningful)
        .or_else(|| tokens.left_biased().filter(meaningful))
    else {
        return Selected::Nothing;
    };
    let mut found: Vec<SyntaxNode> = Vec::new();
    for node in token.ancestors() {
        if is_body_owner(&node) || is_statement(&node) || node.kind() == CLASS_BODY {
            break;
        }
        if node.kind() == PAREN_EXPR || !is_expression(&node) || !extractable(&node) {
            continue;
        }
        if !found.iter().any(|f| f.text_range() == node.text_range()) {
            found.push(node);
        }
    }
    match found.len() {
        0 => Selected::Nothing,
        1 => Selected::One(outermost_parens(&found[0])),
        _ => Selected::Many(found),
    }
}

/// Whether `node` is an expression a body lowers: one with a body around it.
pub(crate) fn is_expression(node: &SyntaxNode) -> bool {
    let Some(owner) = node.ancestors().find(is_body_owner) else {
        return false;
    };
    let (_, map) = Body::lower(&owner);
    map.expr_of(node).is_some()
}

/// Whether the expression `node` can stand on its own: no assignment's target, no operand of
/// `++` or `--`, nothing only a declaration may hold, no case label, no annotation's value.
pub(crate) fn extractable(node: &SyntaxNode) -> bool {
    if matches!(
        node.kind(),
        ASSIGN_EXPR | SUPER_EXPR | CONSTRUCTOR_CALL | ARRAY_INIT
    ) {
        return false;
    }
    let outer = outermost_parens(node);
    let Some(parent) = outer.parent() else {
        return false;
    };
    let target = parent.kind() == ASSIGN_EXPR && parent.children().next().as_ref() == Some(&outer);
    let stepped = matches!(parent.kind(), PREFIX_EXPR | POSTFIX_EXPR)
        && parent
            .children_with_tokens()
            .any(|t| matches!(t.kind(), kinds::PLUS2 | kinds::MINUS2));
    // A method's name is no expression of its own, nor what `new` qualifies.
    let named = matches!(parent.kind(), NEW_EXPR) && node.kind() == kinds::NAME_EXPR;
    let label = node
        .ancestors()
        .take_while(|n| !is_statement(n))
        .any(|n| matches!(n.kind(), SWITCH_LABEL | ANNOTATION));
    if target || stepped || named || label {
        return false;
    }
    // A qualifier that names a type (`Math` of `Math.PI`), by Java's naming custom.
    let qualifier = matches!(
        parent.kind(),
        kinds::FIELD_ACCESS | METHOD_CALL | METHOD_REF
    ) && parent.children().next().as_ref() == Some(&outer);
    !(node.kind() == kinds::NAME_EXPR
        && qualifier
        && node.text().to_string().starts_with(char::is_uppercase))
}

/// `node` with the parentheses around it.
fn outermost_parens(node: &SyntaxNode) -> SyntaxNode {
    let mut outer = node.clone();
    while let Some(parent) = outer.parent().filter(|p| p.kind() == PAREN_EXPR) {
        outer = parent;
    }
    outer
}

/// The expression without the parentheses around it.
fn innermost(node: &SyntaxNode) -> SyntaxNode {
    let mut inner = node.clone();
    while inner.kind() == PAREN_EXPR {
        match inner.children().next() {
            Some(child) => inner = child,
            None => break,
        }
    }
    inner
}

fn subject<'a>(reader: Reader<'a>, node: SyntaxNode) -> Option<Subject<'a>> {
    let owner = node.ancestors().find(is_body_owner)?;
    let (body, map) = Body::lower(&owner);
    let names = BodyNames::resolve(&body);
    let inner = innermost(&node);
    map.expr_of(&inner)?;
    Some(Subject {
        node,
        inner,
        owner,
        body,
        map,
        names,
        reader,
    })
}

pub(crate) fn is_statement(node: &SyntaxNode) -> bool {
    let name = kinds::name(node.kind()).unwrap_or("");
    name.ends_with("_STMT") || node.kind() == LOCAL_VAR_DECL
}

/// The statement of a block or switch group that holds `node`, where a declaration can go.
fn statement_of(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.ancestors()
        .take_while(|n| !is_body_owner(n))
        .find(|n| {
            n.parent()
                .is_some_and(|p| matches!(p.kind(), BLOCK | SWITCH_GROUP))
        })
}

/// Whether `child` of the loop `ancestor` is what it evaluates on every turn rather than its
/// body: a `while`'s or `do`'s condition, a `for`'s condition or update.
fn in_loop_header(ancestor: &SyntaxNode, child: &SyntaxNode) -> bool {
    if is_statement(child) || child.kind() == BLOCK {
        return false;
    }
    if ancestor.kind() != FOR_STMT {
        return true;
    }
    let first_semicolon = ancestor
        .children_with_tokens()
        .find(|t| t.kind() == SEMICOLON)
        .map(|t| t.text_range().start());
    first_semicolon.is_some_and(|at| child.text_range().start() > at)
}

/// The class body the member holding `node` is in.
fn class_body(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.ancestors()
        .find(|n| matches!(n.kind(), CLASS_BODY | ENUM_BODY))
}

/// Whether a member is static (an initializer block too).
fn is_static(member: &SyntaxNode) -> bool {
    let member = if member.kind() == kinds::VARIABLE_DECLARATOR {
        member.parent().unwrap_or_else(|| member.clone())
    } else {
        member.clone()
    };
    member.children_with_tokens().any(|t| t.kind() == STATIC_KW)
        || member
            .children()
            .filter(|c| c.kind() == MODIFIERS)
            .any(|m| m.children_with_tokens().any(|t| t.kind() == STATIC_KW))
}

/// Whether a method says it overrides one: `@Override`.
fn overrides(method: &SyntaxNode) -> bool {
    method
        .children()
        .filter(|c| c.kind() == MODIFIERS)
        .flat_map(|m| m.children())
        .filter(|c| c.kind() == ANNOTATION)
        .any(|a| {
            let text = a.text().to_string();
            text.trim_start_matches('@').trim() == "Override" || text.trim().ends_with(".Override")
        })
}

/// The identifier naming a declaration.
fn name_token(declaration: &SyntaxNode) -> Option<SyntaxToken> {
    declaration
        .children()
        .find(|c| c.kind() == NAME)?
        .children_with_tokens()
        .find_map(|t| t.into_token().filter(|t| t.kind() == IDENT))
}

/// The tokens of `node` without spaces and comments.
fn tokens(node: &SyntaxNode) -> Vec<String> {
    node.descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .filter(|t| {
            !matches!(
                t.kind(),
                WHITESPACE | LINE_COMMENT | BLOCK_COMMENT | DOC_COMMENT
            )
        })
        .map(|t| t.text().to_string())
        .collect()
}

/// `text` on one line, its runs of spaces one space.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The spaces and tabs that start the line holding `at`.
fn line_indent(text: &str, at: usize) -> &str {
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let line = &text[start..];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

/// The indent of the members of `body`: `member`'s own when it starts its line.
fn member_indent(text: &str, body: &SyntaxNode, member: &SyntaxNode) -> String {
    let start = usize::from(member.text_range().start());
    let indent = line_indent(text, start);
    let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
    if line_start + indent.len() == start {
        return indent.to_string();
    }
    let class_indent = line_indent(text, usize::from(body.text_range().start()));
    format!("{class_indent}    ")
}

/// Names for a value written `text` of type `ty`: a getter's property, the last name it is
/// read through, the type's simple name; each with a small first letter.
fn suggestions(ty: Option<&TypeRef>, text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let last = text
        .rsplit(['.', ' ', '('])
        .find(|part| {
            part.chars()
                .next()
                .is_some_and(|c| c.is_alphabetic() || c == '_')
        })
        .unwrap_or("");
    let called = text
        .rsplit_once('.')
        .map_or(text, |(_, after)| after)
        .split('(')
        .next()
        .unwrap_or("");
    let property = ["get", "is", "to", "as"].iter().find_map(|prefix| {
        called
            .strip_prefix(prefix)
            .filter(|rest| rest.starts_with(|c: char| c.is_ascii_uppercase()))
    });
    if let Some(property) = property {
        found.push(small(property));
    }
    let word: String = last
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
        .collect();
    let path = text
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | '.'));
    if !word.is_empty() && path {
        found.push(small(&word));
    }
    match ty {
        Some(TypeRef::Class(class)) => {
            let simple = class.name.rsplit(['.', '$']).next().unwrap_or("value");
            found.push(small(simple));
        }
        Some(TypeRef::Array(_)) => found.push("array".to_string()),
        Some(TypeRef::Primitive(Primitive::Boolean)) => found.push("flag".to_string()),
        Some(TypeRef::Primitive(_)) => found.push("number".to_string()),
        _ => {}
    }
    found.push("value".to_string());
    let mut names = Vec::new();
    for name in found {
        if valid(&name, false) && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

fn small(name: &str) -> String {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// `camelCase` as `CAMEL_CASE`.
fn constant_name(name: &str) -> String {
    let mut out = String::new();
    let mut previous_lower = false;
    for c in name.chars() {
        if c.is_uppercase() && previous_lower {
            out.push('_');
        }
        previous_lower = c.is_lowercase() || c.is_ascii_digit();
        out.extend(c.to_uppercase());
    }
    out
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

fn warning(
    key: &'static str,
    params: Vec<(&'static str, String)>,
    at: Option<Place>,
) -> RenameConflict {
    RenameConflict {
        severity: "warning",
        key,
        params,
        at,
    }
}

#[path = "extract_method.rs"]
pub(super) mod method;

#[cfg(test)]
#[path = "extract_test.rs"]
mod tests;
