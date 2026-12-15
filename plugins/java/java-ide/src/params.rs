//! Parameter info and parameter name hints.
//!
//! Parameter info lists what each method or constructor a call may mean takes, for the call
//! whose argument list the cursor is in, with the argument being typed. Hints put a
//! parameter's name before an argument that is a literal (`copy(path: "a.txt", force: true)`),
//! where every method the call may mean by its number of arguments names that parameter the
//! same way. Names are known for the project's sources and for class files that keep them;
//! the JDK's classes usually do not, and get no hints.

use devforge_java_hir::{Body, Expr};
use devforge_java_resolve::{BodyNames, is_body_owner};
use devforge_java_stubs::{MethodStub, Modifiers, TypeRef};
use devforge_java_syntax::kinds::{
    ARGUMENTS, BLOCK_COMMENT, COMMA, DOC_COMMENT, L_PAREN, LINE_COMMENT, LITERAL, METHOD_CALL,
    MINUS, NEW_EXPR, PLUS, PREFIX_EXPR, R_PAREN, WHITESPACE,
};
use devforge_syntax::{SyntaxNode, TextRange, TextSize};

use super::super::{Project, Reader, SourceFile, Walk, takes};
use super::expected::{candidates, in_body};
use super::type_text;

/// What a call may mean, for parameter info.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SignatureHelp {
    pub signatures: Vec<SignatureInfo>,
    /// The signature that fits the arguments written best.
    pub active: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SignatureInfo {
    /// `copy(String path, boolean force)`.
    pub label: String,
    /// Where each parameter is in `label`, in bytes.
    pub parameters: Vec<[usize; 2]>,
    /// The parameter the argument at the cursor is for, counted among the arguments.
    pub active: usize,
}

/// A parameter's name shown before an argument.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InlayHint {
    /// Where the argument starts, in bytes.
    pub offset: usize,
    /// `name:`
    pub label: String,
    pub kind: &'static str,
    pub pad_right: bool,
}

impl Project {
    /// The methods or constructors the call whose argument list holds `offset` (in bytes) of
    /// `file` may mean; `None` outside one, or where what it calls is not known.
    pub fn signature_help(&self, file: &SourceFile, offset: usize) -> Option<SignatureHelp> {
        let arguments = arguments_at(&file.root, offset)?;
        let call = arguments.parent()?;
        if !matches!(call.kind(), METHOD_CALL | NEW_EXPR) {
            return None;
        }
        let index = arguments
            .children_with_tokens()
            .filter(|t| t.kind() == COMMA && usize::from(t.text_range().end()) <= offset)
            .count();
        self.as_of(file, |project| {
            let reader = Reader::new(project, file);
            let mut found = in_body(&reader, &call, candidates)?;
            if found.is_empty() {
                return None;
            }
            found.sort_by_key(|method| method.parameters.len());
            let written = arguments.children().count().max(index + 1);
            // One that takes the arguments written, or else one that takes more of them.
            let active = found
                .iter()
                .position(|method| takes(method, written))
                .or_else(|| {
                    found.iter().position(|method| {
                        method.parameters.len() >= written
                            || method.modifiers.has(Modifiers::VARARGS)
                    })
                })
                .unwrap_or(0);
            Some(SignatureHelp {
                signatures: found
                    .iter()
                    .map(|method| signature(method, index))
                    .collect(),
                active,
            })
        })
    }

    /// The parameter name hints of the calls in `start..end` (in bytes) of `file`.
    pub fn inlay_hints(&self, file: &SourceFile, start: usize, end: usize) -> Vec<InlayHint> {
        let range = TextRange::new(
            TextSize::from(u32::try_from(start).unwrap_or(u32::MAX)),
            TextSize::from(u32::try_from(end.max(start)).unwrap_or(u32::MAX)),
        );
        self.as_of(file, |project| {
            let reader = Reader::new(project, file);
            let mut hints = Vec::new();
            // Each body once, the outermost ones only: a lambda's calls are in its body.
            let owners = file.root.descendants().filter(|node| {
                is_body_owner(node)
                    && node.text_range().intersect(range).is_some()
                    && !node.ancestors().skip(1).any(|a| is_body_owner(&a))
            });
            for owner in owners {
                let (body, map) = Body::lower(&owner);
                let names = BodyNames::resolve(&body);
                let walk = Walk {
                    reader: &reader,
                    owner: &owner,
                    body: &body,
                    map: &map,
                    names: &names,
                };
                for (expr, lowered) in body.exprs() {
                    let args = match lowered {
                        Expr::Call { args, .. } | Expr::New { args, .. } => args,
                        _ => continue,
                    };
                    let literals: Vec<(usize, SyntaxNode)> = args
                        .iter()
                        .enumerate()
                        .filter_map(|(index, arg)| Some((index, walk.node(*arg)?)))
                        .filter(|(_, node)| node.text_range().intersect(range).is_some())
                        .filter(|(_, node)| is_literal(node))
                        .collect();
                    if literals.is_empty() {
                        continue;
                    }
                    let Some(found) = candidates(&walk, expr) else {
                        continue;
                    };
                    let fitting: Vec<&MethodStub> =
                        found.iter().filter(|m| takes(m, args.len())).collect();
                    for (index, node) in literals {
                        if let Some(name) = shared_name(&fitting, index)
                            && let Some(at) = crate::trimmed(&node)
                        {
                            hints.push(InlayHint {
                                offset: at.start().into(),
                                label: format!("{name}:"),
                                kind: "parameter",
                                pad_right: true,
                            });
                        }
                    }
                }
            }
            hints.sort_by_key(|hint| hint.offset);
            hints
        })
    }
}

/// The argument list whose parentheses hold `offset`, innermost first.
fn arguments_at(root: &SyntaxNode, offset: usize) -> Option<SyntaxNode> {
    let at = TextSize::from(u32::try_from(offset).ok()?);
    // The last token written before the cursor: past an unclosed `(`, the spaces typed after
    // it may be outside the argument list.
    let mut token = root.token_at_offset(at).left_biased()?;
    while matches!(
        token.kind(),
        WHITESPACE | LINE_COMMENT | BLOCK_COMMENT | DOC_COMMENT
    ) || token.text_range().start() >= at
    {
        token = token.prev_token()?;
    }
    token.parent().ancestors().find(|node| {
        if node.kind() != ARGUMENTS {
            return false;
        }
        let open = node
            .children_with_tokens()
            .find(|t| t.kind() == L_PAREN)
            .map(|t| t.text_range().end());
        let close = node
            .children_with_tokens()
            .find(|t| t.kind() == R_PAREN)
            .map(|t| t.text_range().start());
        open.is_some_and(|open| open <= at) && close.is_none_or(|close| at <= close)
    })
}

/// `method` as parameter info shows it, its parameters marked; `index` the argument typed.
fn signature(method: &MethodStub, index: usize) -> SignatureInfo {
    let name = if method.modifiers.has(Modifiers::CONSTRUCTOR) {
        method
            .name
            .rsplit(['.', '$'])
            .next()
            .unwrap_or(&method.name)
    } else {
        &method.name
    };
    let varargs = method.modifiers.has(Modifiers::VARARGS);
    let count = method.parameters.len();
    let mut label = format!("{name}(");
    let mut parameters = Vec::new();
    for (n, parameter) in method.parameters.iter().enumerate() {
        if n > 0 {
            label.push_str(", ");
        }
        let start = label.len();
        let ty = match (&parameter.ty, varargs && n + 1 == count) {
            (TypeRef::Array(element), true) => format!("{}...", type_text(element)),
            (ty, _) => type_text(ty),
        };
        label.push_str(&ty);
        if let Some(name) = &parameter.name {
            label.push(' ');
            label.push_str(name);
        }
        parameters.push([start, label.len()]);
    }
    label.push(')');
    SignatureInfo {
        label,
        parameters,
        active: index,
    }
}

/// Whether `node` is an argument worth a hint: a literal, or a signed number.
fn is_literal(node: &SyntaxNode) -> bool {
    match node.kind() {
        LITERAL => true,
        PREFIX_EXPR => {
            node.children_with_tokens()
                .any(|t| matches!(t.kind(), MINUS | PLUS))
                && node.children().all(|c| c.kind() == LITERAL)
        }
        _ => false,
    }
}

/// The name every method of `methods` gives parameter `index`, when they agree and it says
/// more than the call does: not a varargs parameter, and not the only parameter of a setter.
fn shared_name(methods: &[&MethodStub], index: usize) -> Option<String> {
    let mut names = methods.iter().map(|method| {
        let count = method.parameters.len();
        if method.modifiers.has(Modifiers::VARARGS) && index + 1 >= count {
            return None;
        }
        if count == 1 && is_setter(&method.name) {
            return None;
        }
        method.parameters.get(index)?.name.clone()
    });
    let first = names.next()??;
    names
        .all(|name| name.as_deref() == Some(first.as_str()))
        .then_some(first)
}

/// `setName` and the like, whose one argument the name already says.
fn is_setter(name: &str) -> bool {
    name.strip_prefix("set")
        .and_then(|rest| rest.chars().next())
        .is_some_and(char::is_uppercase)
}

#[cfg(test)]
#[path = "params_test.rs"]
mod tests;
