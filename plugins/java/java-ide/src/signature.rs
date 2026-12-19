//! Change signature: a method's name, return type and parameters (added, removed, renamed,
//! retyped, reordered), with the methods it overrides and those that override it, and every
//! call of them.
//!
//! Each declaration of the family gets the new return type and parameter list; its body uses
//! the parameters' new names. Each call passes its arguments in the new order, a new
//! parameter's default value where it had none. A varargs parameter takes every argument from
//! its place on.

use std::collections::HashSet;
use std::path::PathBuf;

use devforge_java_hir::{Body, Expr};
use devforge_java_resolve::{BodyNames, NameRef};
use devforge_java_syntax::kinds::{
    ARGUMENTS, BLOCK, L_PAREN, METHOD_CALL, METHOD_DECL, METHOD_REF, MODIFIERS, NAME, PARAM,
    PARAM_LIST, R_PAREN, TYPE_PARAMS,
};
use devforge_syntax::{SyntaxNode, TextRange};

use super::rename::{Renamed, valid};
use super::{Place, Project, Rename, RenameConflict, RenameEdit, SourceFile, ident_at};

/// A parameter as a method declares it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureParameter {
    pub name: String,
    /// As written, `String...` for varargs.
    pub type_name: String,
}

/// A method's signature as its declaration writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signature {
    pub name: String,
    pub return_type: String,
    pub parameters: Vec<SignatureParameter>,
    /// How many declarations change with it: it, those it overrides and those overriding.
    pub methods: usize,
}

/// What a change of signature at an offset can do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signing {
    Method(Signature),
    /// Why it cannot: a message key of the plugin.
    Problem(&'static str),
    Nothing,
}

/// One parameter of the new signature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewParameter {
    pub name: String,
    pub type_name: String,
    /// The parameter it was, by index; `None` for a new one.
    pub from: Option<usize>,
    /// What calls pass for a new one.
    pub default: String,
}

/// The signature asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSignature {
    pub name: String,
    pub return_type: String,
    pub parameters: Vec<NewParameter>,
}

/// One declaration of the family.
struct Declaration {
    path: PathBuf,
    method: SyntaxNode,
    place: Place,
}

impl Project {
    /// The signature of the method named at `offset` (bytes) of `file`, which may be newer
    /// than the project's copy of it.
    pub fn prepare_signature(&self, file: &SourceFile, offset: usize) -> Signing {
        self.as_of(file, |project| {
            match project.family_declarations(file, offset) {
                Ok(Some((declarations, _))) => match declarations.first() {
                    Some(first) => Signing::Method(signature_of(&first.method, declarations.len())),
                    None => Signing::Nothing,
                },
                Ok(None) => Signing::Nothing,
                Err(problem) => Signing::Problem(problem),
            }
        })
    }

    /// The edits that give the method named at `offset` the signature `new`.
    pub fn change_signature(
        &self,
        file: &SourceFile,
        offset: usize,
        new: &NewSignature,
    ) -> Result<Rename, &'static str> {
        self.as_of(file, |project| {
            let (declarations, renamed) = project
                .family_declarations(file, offset)?
                .ok_or("java.signature.nothing")?;
            let first = declarations.first().ok_or("java.signature.nothing")?;
            let old = signature_of(&first.method, declarations.len());
            check(new, &old)?;
            let mut out = Rename::default();
            if new.name != old.name {
                let renaming =
                    project.renaming(&renamed, &first.place, &old.name, &new.name, false)?;
                out.edits.extend(renaming.edits);
                out.conflicts.extend(renaming.conflicts);
            }
            let parameters_changed = new.parameters.len() != old.parameters.len()
                || new.parameters.iter().enumerate().any(|(index, p)| {
                    p.from != Some(index)
                        || old
                            .parameters
                            .get(index)
                            .is_some_and(|o| o.name != p.name || o.type_name != p.type_name)
                });
            for declaration in &declarations {
                let Some(source) = project.file(&declaration.path) else {
                    continue;
                };
                declare(source, &declaration.method, new, &mut out);
            }
            if parameters_changed {
                let mut seen = HashSet::new();
                let varargs = old
                    .parameters
                    .last()
                    .is_some_and(|p| p.type_name.ends_with("..."));
                let mut calls = Vec::new();
                for declaration in &declarations {
                    let Some(source) = project.file(&declaration.path) else {
                        continue;
                    };
                    for used in project.usages_in(source, declaration.place.start) {
                        if seen.insert((used.path.clone(), used.start))
                            && !declarations.iter().any(|d| d.place == used)
                        {
                            calls.push(used);
                        }
                    }
                }
                // Calls in the arguments of others first: their edits go into those arguments.
                calls.sort_by(|a, b| (&a.path, b.start).cmp(&(&b.path, a.start)));
                for used in &calls {
                    project.call(used, new, old.parameters.len(), varargs, &mut out);
                }
            }
            out.edits
                .sort_by(|a, b| (&a.path, a.start, a.end).cmp(&(&b.path, b.start, b.end)));
            out.edits
                .dedup_by(|a, b| a.path == b.path && a.start == b.start && a.end == b.end);
            Ok(out)
        })
    }

    /// The declarations of the method named at `offset` and of those it overrides or that
    /// override it, the one asked about first.
    fn family_declarations(
        &self,
        file: &SourceFile,
        offset: usize,
    ) -> Result<Option<(Vec<Declaration>, Renamed)>, &'static str> {
        let Some((renamed, place)) = self.renamed(file, offset).map_err(|problem| {
            if problem == "java.rename.not-in-sources" {
                "java.signature.not-in-sources"
            } else {
                problem
            }
        })?
        else {
            return Ok(None);
        };
        let Renamed::Method(owner, at) = &renamed else {
            return Err("java.signature.not-method");
        };
        let family = self
            .method_family(owner, *at)
            .map_err(|_| "java.signature.overrides-library")?;
        let mut places = vec![place];
        places.extend(
            family
                .iter()
                .filter_map(|(owner, method)| self.method_place(owner, method)),
        );
        let mut seen = HashSet::new();
        let mut declarations = Vec::new();
        for place in places {
            if !seen.insert((place.path.clone(), place.start)) {
                continue;
            }
            let Some(source) = self.file(&place.path) else {
                continue;
            };
            let Some(method) = ident_at(&source.root, place.start)
                .and_then(|ident| ident.parent().parent())
                .filter(|m| m.kind() == METHOD_DECL)
            else {
                continue;
            };
            declarations.push(Declaration {
                path: place.path.clone(),
                method,
                place,
            });
        }
        if declarations.is_empty() {
            return Err("java.signature.not-method");
        }
        Ok(Some((declarations, renamed)))
    }

    /// The arguments of the call named at `used` in the new order.
    fn call(
        &self,
        used: &Place,
        new: &NewSignature,
        count: usize,
        varargs: bool,
        out: &mut Rename,
    ) {
        let Some(source) = self.file(&used.path) else {
            return;
        };
        let Some(call) = ident_at(&source.root, used.start).and_then(|i| i.parent().parent())
        else {
            return;
        };
        match call.kind() {
            METHOD_CALL => {}
            METHOD_REF => {
                out.conflicts.push(conflict(
                    "error",
                    "java.signature.reference",
                    Vec::new(),
                    Some(used.clone()),
                ));
                return;
            }
            _ => return,
        }
        let Some(arguments) = call.children().find(|c| c.kind() == ARGUMENTS) else {
            return;
        };
        let originals: Vec<String> = arguments
            .children()
            .map(|a| a.text().to_string().trim().to_string())
            .collect();
        // Each argument with the edits already made inside it.
        let args: Vec<String> = arguments
            .children()
            .map(|a| absorbed(source, a.text_range(), out))
            .collect();
        // What each old parameter was given: a varargs one, every argument from its place.
        let mut given: Vec<String> = args.iter().take(count).cloned().collect();
        if varargs && count > 0 {
            given.truncate(count - 1);
            given.push(
                args.get(count - 1..)
                    .map(|rest| rest.join(", "))
                    .unwrap_or_default(),
            );
        }
        let mut passed = Vec::new();
        for parameter in &new.parameters {
            match parameter.from {
                Some(index) => match given.get(index) {
                    Some(text) if !text.is_empty() => passed.push(text.clone()),
                    // An empty varargs stays empty.
                    Some(_) => {}
                    None => {
                        out.conflicts.push(conflict(
                            "error",
                            "java.signature.arguments",
                            Vec::new(),
                            Some(used.clone()),
                        ));
                        return;
                    }
                },
                None if parameter.default.trim().is_empty() => {
                    out.conflicts.push(conflict(
                        "error",
                        "java.signature.default-missing",
                        vec![("name", parameter.name.clone())],
                        Some(used.clone()),
                    ));
                    return;
                }
                None => passed.push(parameter.default.trim().to_string()),
            }
        }
        if passed == originals {
            return;
        }
        let Some(inside) = between_parens(&arguments, L_PAREN, R_PAREN) else {
            return;
        };
        edit(source, inside, passed.join(", "), out);
    }
}

/// Whether `new` can replace `old`: names and types allowed, each old parameter kept once,
/// varargs last.
fn check(new: &NewSignature, old: &Signature) -> Result<(), &'static str> {
    if !valid(&new.name, false) {
        return Err("java.signature.invalid-name");
    }
    if !type_like(&new.return_type) || new.return_type.contains("...") {
        return Err("java.signature.invalid-type");
    }
    let mut names = HashSet::new();
    let mut kept = HashSet::new();
    let last = new.parameters.len().saturating_sub(1);
    for (index, parameter) in new.parameters.iter().enumerate() {
        if !valid(&parameter.name, false) {
            return Err("java.signature.invalid-name");
        }
        if !names.insert(parameter.name.as_str()) {
            return Err("java.signature.duplicate");
        }
        if !type_like(&parameter.type_name) || parameter.type_name == "void" {
            return Err("java.signature.invalid-type");
        }
        if parameter.type_name.ends_with("...") && index != last {
            return Err("java.signature.varargs-last");
        }
        if let Some(from) = parameter.from
            && (from >= old.parameters.len() || !kept.insert(from))
        {
            return Err("java.signature.invalid-parameter");
        }
    }
    Ok(())
}

/// Whether `text` may be a Java type as written: names, dots, type arguments, array brackets.
fn type_like(text: &str) -> bool {
    let text = text.trim();
    let mut depth = 0i32;
    for c in text.chars() {
        match c {
            '<' => depth += 1,
            '>' => depth -= 1,
            c if c.is_alphanumeric()
                || matches!(c, '_' | '$' | '.' | ',' | '?' | ' ' | '[' | ']' | '@') => {}
            _ => return false,
        }
        if depth < 0 {
            return false;
        }
    }
    depth == 0 && text.starts_with(|c: char| c.is_alphabetic() || c == '_' || c == '$')
}

/// The signature `method` declares.
pub(super) fn signature_of(method: &SyntaxNode, methods: usize) -> Signature {
    let name = method
        .children()
        .find(|c| c.kind() == NAME)
        .map(|n| n.text().to_string())
        .unwrap_or_default();
    let return_type = return_type(method)
        .map(|t| one_line(&t.text().to_string()))
        .unwrap_or_default();
    let parameters = parameters(method)
        .iter()
        .map(|p| SignatureParameter {
            name: p
                .children()
                .find(|c| c.kind() == NAME)
                .map(|n| n.text().to_string())
                .unwrap_or_default(),
            type_name: parameter_type(p),
        })
        .collect();
    Signature {
        name,
        return_type,
        parameters,
        methods,
    }
}

/// The node of a method's return type: what comes before its name, after its modifiers and
/// type parameters.
fn return_type(method: &SyntaxNode) -> Option<SyntaxNode> {
    method
        .children()
        .take_while(|c| c.kind() != NAME)
        .filter(|c| !matches!(c.kind(), MODIFIERS | TYPE_PARAMS))
        .last()
}

fn parameters(method: &SyntaxNode) -> Vec<SyntaxNode> {
    method
        .children()
        .find(|c| c.kind() == PARAM_LIST)
        .map(|l| l.children().filter(|p| p.kind() == PARAM).collect())
        .unwrap_or_default()
}

/// A parameter's type as written: after its modifiers, before its name, `...` included.
fn parameter_type(parameter: &SyntaxNode) -> String {
    let mut text = String::new();
    for element in parameter.children_with_tokens() {
        match element.kind() {
            MODIFIERS => continue,
            NAME => break,
            _ => match &element {
                devforge_syntax::NodeOrToken::Node(node) => text.push_str(&node.text().to_string()),
                devforge_syntax::NodeOrToken::Token(token) => text.push_str(token.text()),
            },
        }
    }
    one_line(text.trim())
}

/// A declaration with the new return type, parameter list and parameter names in its body.
fn declare(source: &SourceFile, method: &SyntaxNode, new: &NewSignature, out: &mut Rename) {
    if let Some(node) = return_type(method)
        && one_line(&node.text().to_string()) != new.return_type.trim()
    {
        edit(
            source,
            node.text_range(),
            new.return_type.trim().to_string(),
            out,
        );
    }
    let old = parameters(method);
    let mut written = Vec::new();
    for parameter in &new.parameters {
        let text = match parameter.from.and_then(|i| old.get(i)) {
            Some(was) => {
                let old_type = parameter_type(was);
                let old_name = was
                    .children()
                    .find(|c| c.kind() == NAME)
                    .map(|n| n.text().to_string())
                    .unwrap_or_default();
                let modifiers = was
                    .children()
                    .find(|c| c.kind() == MODIFIERS)
                    .map(|m| format!("{} ", one_line(&m.text().to_string())))
                    .unwrap_or_default();
                if old_type == parameter.type_name.trim() && old_name == parameter.name {
                    one_line(&was.text().to_string())
                } else {
                    format!(
                        "{modifiers}{} {}",
                        parameter.type_name.trim(),
                        parameter.name
                    )
                }
            }
            None => format!("{} {}", parameter.type_name.trim(), parameter.name),
        };
        written.push(text);
    }
    let list = method.children().find(|c| c.kind() == PARAM_LIST);
    let current: Vec<String> = old
        .iter()
        .map(|p| one_line(&p.text().to_string()))
        .collect();
    if let Some(list) = list
        && written != current
        && let Some(inside) = between_parens(&list, L_PAREN, R_PAREN)
    {
        edit(source, inside, written.join(", "), out);
    }
    // The body: renamed parameters by their new names; removed ones it still uses, a warning.
    if method.children().all(|c| c.kind() != BLOCK) {
        return;
    }
    let (body, map) = Body::lower(method);
    let names = BodyNames::resolve(&body);
    let path = &source.path;
    for (id, expr) in body.exprs() {
        let Expr::Name(name) = expr else {
            continue;
        };
        let Some(NameRef::Local(pat)) = names.name(id) else {
            continue;
        };
        let Some(index) = body.params.iter().position(|p| *p == pat) else {
            continue;
        };
        let Some((_, range)) = map.expr_syntax(id) else {
            continue;
        };
        match new.parameters.iter().find(|p| p.from == Some(index)) {
            Some(kept) if kept.name != *name => {
                edit(source, range, kept.name.clone(), out);
            }
            Some(_) => {}
            None => {
                let at = Place {
                    path: path.clone(),
                    start: range.start().into(),
                    end: range.end().into(),
                };
                if !out
                    .conflicts
                    .iter()
                    .any(|c| c.key == "java.signature.removed-used" && c.at.as_ref() == Some(&at))
                {
                    out.conflicts.push(conflict(
                        "error",
                        "java.signature.removed-used",
                        vec![("name", name.clone())],
                        Some(at),
                    ));
                }
            }
        }
    }
    // A new parameter named as a local of the body.
    for parameter in new.parameters.iter().filter(|p| p.from.is_none()) {
        let clash = body.pats().any(|(pat, p)| {
            !body.params.contains(&pat)
                && matches!(p, devforge_java_hir::Pat::Bind { name: Some(n), .. } if *n == parameter.name)
        });
        if clash {
            out.conflicts.push(conflict(
                "error",
                "java.signature.variable-exists",
                vec![("name", parameter.name.clone())],
                None,
            ));
        }
    }
}

/// The range between the `open` and `close` tokens of `node`.
fn between_parens(
    node: &SyntaxNode,
    open: devforge_syntax::SyntaxKind,
    close: devforge_syntax::SyntaxKind,
) -> Option<TextRange> {
    let start = node
        .children_with_tokens()
        .find(|t| t.kind() == open)?
        .text_range()
        .end();
    let end = node
        .children_with_tokens()
        .filter(|t| t.kind() == close)
        .last()?
        .text_range()
        .start();
    (start <= end).then(|| TextRange::new(start, end))
}

/// The text of `range` of `source` with the edits of `out` inside it made, those edits taken
/// out of `out`.
fn absorbed(source: &SourceFile, range: TextRange, out: &mut Rename) -> String {
    let (start, end) = (usize::from(range.start()), usize::from(range.end()));
    let mut inside: Vec<RenameEdit> = Vec::new();
    out.edits.retain(|e| {
        let within = e.path == source.path && e.start >= start && e.end <= end;
        if within {
            inside.push(e.clone());
        }
        !within
    });
    inside.sort_by_key(|e| e.start);
    let mut text = String::new();
    let mut last = start;
    for edit in inside {
        if edit.start < last {
            continue;
        }
        text.push_str(&source.text[last..edit.start]);
        text.push_str(&edit.text);
        last = edit.end;
    }
    text.push_str(&source.text[last..end]);
    text.trim().to_string()
}

fn edit(source: &SourceFile, range: TextRange, text: String, out: &mut Rename) {
    let (start, end) = (usize::from(range.start()), usize::from(range.end()));
    if source.text[start..end] == text {
        return;
    }
    out.edits.push(RenameEdit {
        path: source.path.clone(),
        start,
        end,
        old: source.text[start..end].to_string(),
        text,
        category: "code",
    });
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn conflict(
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

#[cfg(test)]
#[path = "signature_test.rs"]
mod tests;
