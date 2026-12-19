//! Smart type completion: the type the code expects where a name is typed, the type of an
//! expression, and whether one fits the other.
//!
//! A type is expected in a variable's initializer (its declared type, not `var`), after
//! `return` (the method's return type), in an argument (the parameter's type, when every
//! method or constructor that may be called agrees on it) and on the right of `=` (the type of
//! what is assigned). `Object` is no expectation: everything fits it.

use devforge_java_hir::{Body, Expr, ExprId, LiteralKind, Pat};
use devforge_java_resolve::{BodyNames, FieldLookup, NameRef, is_body_owner};
use devforge_java_stubs::{ClassRef, MethodStub, Modifiers, Primitive, TypeRef, type_ref};
use devforge_java_syntax::AstNode;
use devforge_java_syntax::kinds::{
    ARGUMENTS, ASSIGN_EXPR, LAMBDA_EXPR, METHOD_DECL, NEW_EXPR, RETURN_STMT, VARIABLE_DECLARATOR,
};
use devforge_java_syntax::nodes;
use devforge_syntax::SyntaxNode;

use super::super::{Reader, Receiver, Walk, takes};
use super::Collector;

const OBJECT: &str = "java.lang.Object";

impl Collector<'_> {
    /// The type the code expects of what is typed at `context`; `None` where it expects none
    /// (or only `Object`).
    pub(super) fn expected(&self, context: &SyntaxNode) -> Option<TypeRef> {
        let node = if self.constructing {
            context.ancestors().find(|n| n.kind() == NEW_EXPR)?
        } else {
            context.clone()
        };
        let parent = node.parent()?;
        let reader = &self.reader;
        let expected = match parent.kind() {
            VARIABLE_DECLARATOR => {
                let owner = parent.parent()?;
                let written = owner.children().find_map(nodes::Type::cast)?;
                if written.syntax().text().to_string().trim() == "var" {
                    return None;
                }
                reader.resolve_type(&type_ref(Some(written)), &owner)
            }
            RETURN_STMT => {
                let method = parent
                    .ancestors()
                    .find(|n| matches!(n.kind(), METHOD_DECL | LAMBDA_EXPR))
                    .filter(|n| n.kind() == METHOD_DECL)?;
                let written = method.children().find_map(nodes::Type::cast)?;
                reader.resolve_type(&type_ref(Some(written)), &method)
            }
            ASSIGN_EXPR => {
                let target = parent.children().next()?;
                if target == node {
                    return None;
                }
                in_body(reader, &target, expr_type)?
            }
            ARGUMENTS => {
                let call = parent.parent()?;
                let index = parent.children().position(|c| c == node)?;
                in_body(reader, &call, |walk, expr| {
                    parameter_type(walk, expr, index)
                })?
            }
            _ => return None,
        };
        match &expected {
            TypeRef::Unknown | TypeRef::Variable(_) | TypeRef::Primitive(Primitive::Void) => None,
            TypeRef::Class(class) if class.name == OBJECT => None,
            _ => Some(expected),
        }
    }
}

/// What `ask` answers of the expression at `node`, in the body it is in.
pub(super) fn in_body<T>(
    reader: &Reader<'_>,
    node: &SyntaxNode,
    ask: impl FnOnce(&Walk<'_, '_>, ExprId) -> Option<T>,
) -> Option<T> {
    let owner = node.ancestors().find(is_body_owner)?;
    let (body, map) = Body::lower(&owner);
    let expr = map.expr_of(node)?;
    let names = BodyNames::resolve(&body);
    let walk = Walk {
        reader,
        owner: &owner,
        body: &body,
        map: &map,
        names: &names,
    };
    ask(&walk, expr)
}

/// The methods or constructors the call or `new` `expr` may mean, whatever their number
/// of parameters; `None` where that is not known.
pub(super) fn candidates(walk: &Walk<'_, '_>, expr: ExprId) -> Option<Vec<MethodStub>> {
    let reader = walk.reader;
    let node = walk.node(expr)?;
    match &walk.body[expr] {
        Expr::Call { receiver, name, .. } => {
            let classes = match receiver {
                Some(receiver) => match walk.receiver(*receiver)? {
                    Receiver::Class(class) => vec![class],
                    Receiver::Package(_) => return None,
                },
                None => reader.callee_classes(&node, name),
            };
            let found = classes
                .iter()
                .map(|class| reader.members.methods(class, name))
                .find(|found| !found.is_empty())?;
            Some(found.into_iter().map(|(_, method)| method).collect())
        }
        Expr::New { ty, .. } => {
            let TypeRef::Class(class) = reader.resolve_type(ty, &node) else {
                return None;
            };
            Some(reader.members.constructors(&class.name))
        }
        _ => None,
    }
}

/// The type of argument `index` of the call or `new` `expr`, when every method or
/// constructor it may call takes the same type there.
fn parameter_type(walk: &Walk<'_, '_>, expr: ExprId, index: usize) -> Option<TypeRef> {
    let count = match &walk.body[expr] {
        Expr::Call { args, .. } | Expr::New { args, .. } => args.len(),
        _ => return None,
    };
    let candidates: Vec<MethodStub> = candidates(walk, expr)?
        .into_iter()
        .filter(|method| takes(method, count))
        .collect();
    let mut types = candidates.iter().map(|method| {
        let count = method.parameters.len();
        let varargs = method.modifiers.has(Modifiers::VARARGS);
        let at = index.min(count.checked_sub(1)?);
        let ty = &method.parameters.get(at)?.ty;
        match ty {
            TypeRef::Array(element) if varargs && index + 1 >= count => Some((**element).clone()),
            _ => Some(ty.clone()),
        }
    });
    let first = types.next()??;
    types.all(|ty| ty.as_ref() == Some(&first)).then_some(first)
}

/// The type of expression `expr`, when it is known without inference.
pub(in crate::navigate) fn expr_type(walk: &Walk<'_, '_>, expr: ExprId) -> Option<TypeRef> {
    let reader = walk.reader;
    let node = walk.node(expr)?;
    let class = |name: &str| TypeRef::Class(ClassRef::named(name));
    match &walk.body[expr] {
        Expr::Literal { kind, .. } => Some(match kind {
            LiteralKind::Int => TypeRef::Primitive(Primitive::Int),
            LiteralKind::Long => TypeRef::Primitive(Primitive::Long),
            LiteralKind::Float => TypeRef::Primitive(Primitive::Float),
            LiteralKind::Double => TypeRef::Primitive(Primitive::Double),
            LiteralKind::Char => TypeRef::Primitive(Primitive::Char),
            LiteralKind::String | LiteralKind::TextBlock => class("java.lang.String"),
            LiteralKind::True | LiteralKind::False => TypeRef::Primitive(Primitive::Boolean),
            LiteralKind::Null => return None,
        }),
        Expr::Name(name) => match walk.names.name(expr) {
            Some(NameRef::Local(pat)) => match &walk.body[pat] {
                Pat::Bind { ty: Some(ty), .. } => Some(reader.resolve_type(ty, &node)),
                _ => None,
            },
            _ => reader
                .enclosing_field(&node, name)
                .map(|(_, ty)| ty)
                .or_else(|| reader.imported_field(name).map(|(_, field)| field.ty)),
        },
        Expr::This { qualifier: None } => reader
            .enclosing_classes(&node)
            .into_iter()
            .next()
            .map(|name| class(&name)),
        Expr::Field { receiver, name } => {
            if let Some(TypeRef::Array(_)) = expr_type(walk, *receiver)
                && name == "length"
            {
                return Some(TypeRef::Primitive(Primitive::Int));
            }
            match walk.receiver(*receiver)? {
                Receiver::Class(owner) => match reader.members.field(&owner, name) {
                    FieldLookup::Found(_, field) => Some(field.ty),
                    _ => None,
                },
                Receiver::Package(_) => None,
            }
        }
        Expr::Call { .. } => {
            let Expr::Call { args, name, .. } = &walk.body[expr] else {
                return None;
            };
            let classes = match &walk.body[expr] {
                Expr::Call {
                    receiver: Some(receiver),
                    ..
                } => match walk.receiver(*receiver)? {
                    Receiver::Class(class) => vec![class],
                    Receiver::Package(_) => return None,
                },
                _ => reader.callee_classes(&node, name),
            };
            let methods = classes
                .iter()
                .map(|class| reader.members.methods(class, name))
                .find(|found| !found.is_empty())?;
            let mut matching = methods.iter().filter(|(_, m)| takes(m, args.len()));
            let (_, method) = matching.next()?;
            if matching.next().is_some() || !method.type_parameters.is_empty() {
                return None;
            }
            Some(method.return_type.clone())
        }
        Expr::New { ty, .. } => Some(reader.resolve_type(ty, &node)),
        Expr::Cast { types, .. } => Some(reader.resolve_type(types.first()?, &node)),
        Expr::Unary { op, expr, .. } => match op.as_str() {
            "!" => Some(TypeRef::Primitive(Primitive::Boolean)),
            _ => expr_type(walk, *expr),
        },
        Expr::Binary { op, lhs, rhs } => match op.as_str() {
            "==" | "!=" | "<" | ">" | "<=" | ">=" | "&&" | "||" => {
                Some(TypeRef::Primitive(Primitive::Boolean))
            }
            "+" => {
                let left = expr_type(walk, *lhs);
                let right = expr_type(walk, *rhs);
                let string = |ty: &Option<TypeRef>| matches!(ty, Some(TypeRef::Class(c)) if c.name == "java.lang.String");
                if string(&left) || string(&right) {
                    Some(class("java.lang.String"))
                } else {
                    left
                }
            }
            _ => expr_type(walk, *lhs),
        },
        Expr::InstanceOf { .. } => Some(TypeRef::Primitive(Primitive::Boolean)),
        Expr::Conditional { then, .. } => expr_type(walk, *then),
        Expr::Assign { target, .. } => expr_type(walk, *target),
        Expr::Index { array, .. } => match expr_type(walk, *array)? {
            TypeRef::Array(element) => Some(*element),
            _ => None,
        },
        Expr::ClassLiteral(_) => Some(class("java.lang.Class")),
        _ => None,
    }
}

/// Whether a value of type `ty` can be given where `expected` is: the same type, a subtype,
/// a wider primitive, or boxed or unboxed.
pub(super) fn fits(reader: &Reader<'_>, ty: &TypeRef, expected: &TypeRef) -> bool {
    match (ty, expected) {
        (TypeRef::Primitive(Primitive::Void), _) => false,
        (TypeRef::Primitive(p), TypeRef::Primitive(q)) => p == q || widens(*p, *q),
        (TypeRef::Primitive(p), TypeRef::Class(c)) => boxed(*p) == Some(c.name.as_str()),
        (TypeRef::Class(c), TypeRef::Primitive(q)) => {
            unboxed(&c.name).is_some_and(|p| p == *q || widens(p, *q))
        }
        (TypeRef::Class(c), TypeRef::Class(e)) => {
            c.name == e.name || reader.members.ancestors(&c.name).contains(&e.name)
        }
        (TypeRef::Array(a), TypeRef::Array(b)) => match (&**a, &**b) {
            (TypeRef::Primitive(p), TypeRef::Primitive(q)) => p == q,
            (a, b) => fits(reader, a, b),
        },
        _ => false,
    }
}

/// Whether primitive `from` widens to `to` (JLS 5.1.2).
fn widens(from: Primitive, to: Primitive) -> bool {
    use Primitive::{Byte, Char, Double, Float, Int, Long, Short};
    matches!(
        (from, to),
        (Byte, Short | Int | Long | Float | Double)
            | (Short | Char, Int | Long | Float | Double)
            | (Int, Long | Float | Double)
            | (Long, Float | Double)
            | (Float, Double)
    )
}

const BOXES: &[(Primitive, &str)] = &[
    (Primitive::Boolean, "java.lang.Boolean"),
    (Primitive::Byte, "java.lang.Byte"),
    (Primitive::Short, "java.lang.Short"),
    (Primitive::Char, "java.lang.Character"),
    (Primitive::Int, "java.lang.Integer"),
    (Primitive::Long, "java.lang.Long"),
    (Primitive::Float, "java.lang.Float"),
    (Primitive::Double, "java.lang.Double"),
];

fn boxed(primitive: Primitive) -> Option<&'static str> {
    BOXES.iter().find(|(p, _)| *p == primitive).map(|(_, c)| *c)
}

fn unboxed(class: &str) -> Option<Primitive> {
    BOXES.iter().find(|(_, c)| *c == class).map(|(p, _)| *p)
}

/// Whether the class `binary` is or extends `ancestor`.
pub(super) fn is_a(reader: &Reader<'_>, binary: &str, ancestor: &str) -> bool {
    binary == ancestor
        || reader
            .members
            .ancestors(binary)
            .iter()
            .any(|a| a == ancestor)
}
