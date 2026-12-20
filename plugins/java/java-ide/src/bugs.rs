//! Code that compiles but is probably not what was meant: strings compared with `==` or `!=`
//! (which compares references), and a variable or field assigned to itself.
//!
//! Each is a warning only where the types are known without inference, so a guess never
//! shows.

use std::collections::BTreeMap;

use devforge_java_hir::{Body, Expr, ExprId, LiteralKind};
use devforge_java_resolve::{BodyNames, is_body_owner};
use devforge_java_stubs::TypeRef;
use devforge_syntax::SyntaxNode;

use super::complete::expected::expr_type;
use super::{Project, Reader, SourceFile, Walk};
use crate::Diagnostic;

pub(super) const STRING_EQUALITY: &str = "java.bugs.string-equality";
pub(super) const SELF_ASSIGNMENT: &str = "java.bugs.self-assignment";

impl Project {
    /// The probable bugs of `file`, in the order of the text.
    pub(super) fn probable_bugs(&self, file: &SourceFile) -> Vec<Diagnostic> {
        let reader = Reader::new(self, file);
        let mut found = Vec::new();
        for owner in file.root.descendants().filter(is_body_owner) {
            let (body, map) = Body::lower(&owner);
            let names = BodyNames::resolve(&body);
            let walk = Walk {
                reader: &reader,
                owner: &owner,
                body: &body,
                map: &map,
                names: &names,
            };
            for (id, expr) in body.exprs() {
                match expr {
                    Expr::Binary { op, lhs, rhs }
                        if (op == "==" || op == "!=")
                            && is_string(&walk, *lhs)
                            && is_string(&walk, *rhs) =>
                    {
                        report(&walk, id, STRING_EQUALITY, op, &mut found);
                    }
                    Expr::Assign { op, target, value }
                        if op == "=" && same_variable(&walk, *target, *value) =>
                    {
                        let name = walk
                            .node(*target)
                            .map(|n| n.text().to_string().trim().to_string())
                            .unwrap_or_default();
                        report(&walk, id, SELF_ASSIGNMENT, &name, &mut found);
                    }
                    _ => {}
                }
            }
        }
        found.sort_by(|a, b| (a.start, a.end, a.key).cmp(&(b.start, b.end, b.key)));
        found.dedup();
        found
    }
}

fn report(
    walk: &Walk<'_, '_>,
    id: ExprId,
    key: &'static str,
    name: &str,
    found: &mut Vec<Diagnostic>,
) {
    let Some(node) = walk.node(id) else {
        return;
    };
    let Some(range) = crate::trimmed(&node) else {
        return;
    };
    let mut params = BTreeMap::new();
    params.insert("name", name.to_string());
    found.push(Diagnostic {
        start: range.start().raw(),
        end: range.end().raw(),
        severity: "warning",
        key,
        params,
    });
}

/// Whether `expr` is known to be a `String` (never `null` written out).
fn is_string(walk: &Walk<'_, '_>, expr: ExprId) -> bool {
    if let Expr::Literal {
        kind: LiteralKind::Null,
        ..
    } = &walk.body[expr]
    {
        return false;
    }
    matches!(expr_type(walk, expr), Some(TypeRef::Class(class)) if class.name == "java.lang.String")
}

/// Whether `target` and `value` name the same variable: the same simple name standing for the
/// same thing, or `this.name` on both sides.
fn same_variable(walk: &Walk<'_, '_>, target: ExprId, value: ExprId) -> bool {
    match (&walk.body[target], &walk.body[value]) {
        (Expr::Name(a), Expr::Name(b)) => {
            a == b && walk.names.name(target) == walk.names.name(value)
        }
        (
            Expr::Field {
                receiver: ra,
                name: a,
            },
            Expr::Field {
                receiver: rb,
                name: b,
            },
        ) => {
            a == b
                && matches!(walk.body[*ra], Expr::This { qualifier: None })
                && matches!(walk.body[*rb], Expr::This { qualifier: None })
        }
        _ => false,
    }
}

/// The operands of the binary expression `node`, as written.
pub(super) fn operands(node: &SyntaxNode) -> Option<(SyntaxNode, SyntaxNode)> {
    let mut children = node.children();
    let lhs = children.next()?;
    let rhs = children.next()?;
    Some((lhs, rhs))
}

#[cfg(test)]
#[path = "bugs_test.rs"]
mod tests;
