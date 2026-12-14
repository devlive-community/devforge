//! Postfix templates: after `expression.`, a name that turns the expression into the code
//! around it. Those that make a statement (`var`, `if`, `for`, `return`…) are offered where
//! the expression is a statement of its own; those that make an expression (`not`, `par`,
//! `cast`) anywhere. Each fits the expression's type: `if` a boolean, `for` an array or an
//! `Iterable`, `null` a reference; one of unknown type gets those that fit any.

use devforge_java_stubs::{Primitive, TypeArgument, TypeRef};
use devforge_java_syntax::kinds::EXPR_STMT;
use devforge_syntax::SyntaxNode;

use super::expected::is_a;
use super::{Collector, Completion, type_text};

/// Type names that make no variable name with a small first letter.
const KEYWORDS: &[&str] = &[
    "boolean", "byte", "char", "class", "double", "float", "int", "long", "short", "void",
];

const ITERABLE: &str = "java.lang.Iterable";
const THROWABLE: &str = "java.lang.Throwable";

/// What a template needs the expression's type to be.
enum Fits {
    Any,
    Boolean,
    Reference,
    Iterable,
    Indexed,
    Throwable,
}

/// The templates: name, what it fits, whether it makes a statement, and its text, where `$e`
/// is the expression, `$t` its type, `$n` a name for it and `$v` the element's type.
const TEMPLATES: &[(&str, Fits, bool, &str)] = &[
    ("var", Fits::Any, true, "$t ${1:$n} = $e;${0}"),
    ("if", Fits::Boolean, true, "if ($e) \\{\n\t${0}\n\\}"),
    ("else", Fits::Boolean, true, "if (!$e) \\{\n\t${0}\n\\}"),
    ("while", Fits::Boolean, true, "while ($e) \\{\n\t${0}\n\\}"),
    (
        "null",
        Fits::Reference,
        true,
        "if ($e == null) \\{\n\t${0}\n\\}",
    ),
    (
        "nn",
        Fits::Reference,
        true,
        "if ($e != null) \\{\n\t${0}\n\\}",
    ),
    (
        "for",
        Fits::Iterable,
        true,
        "for ($v ${1:item} : $e) \\{\n\t${0}\n\\}",
    ),
    (
        "fori",
        Fits::Indexed,
        true,
        "for (int ${1:i} = 0; ${1:i} < $e.length; ${1:i}++) \\{\n\t${0}\n\\}",
    ),
    ("return", Fits::Any, true, "return $e;${0}"),
    ("throw", Fits::Throwable, true, "throw $e;${0}"),
    ("sout", Fits::Any, true, "System.out.println($e);${0}"),
    ("not", Fits::Boolean, false, "!$e${0}"),
    ("par", Fits::Any, false, "($e)${0}"),
    ("cast", Fits::Any, false, "((${1:Object}) $e)${0}"),
];

impl Collector<'_> {
    /// The postfix templates for the expression at `node`, of type `ty`, typed after at
    /// `context`.
    pub(super) fn postfix(
        &mut self,
        node: &SyntaxNode,
        ty: Option<&TypeRef>,
        context: &SyntaxNode,
    ) {
        let range = node.text_range();
        let start = usize::from(range.start());
        let Some(text) = self.reader.file.text.get(start..usize::from(range.end())) else {
            return;
        };
        if self.call_follows {
            return;
        }
        let statement = context.parent().is_some_and(|p| p.kind() == EXPR_STMT);
        let written = escape(text.trim());
        let element = ty.and_then(|ty| self.element(ty));
        for (name, fits, makes_statement, template) in TEMPLATES {
            if *makes_statement && !statement {
                continue;
            }
            if !self.fits(fits, ty, element.as_ref()) {
                continue;
            }
            if *name == "var" && matches!(ty, Some(TypeRef::Primitive(Primitive::Void))) {
                continue;
            }
            let type_name = ty.map_or_else(|| "var".to_string(), type_text);
            // The expression last: a Java name may hold a `$`.
            let insert = template
                .replace("$t", &escape(&type_name))
                .replace("$n", &suggested_name(ty, text))
                .replace(
                    "$v",
                    &escape(
                        &element
                            .as_ref()
                            .map_or_else(|| "var".to_string(), type_text),
                    ),
                )
                .replace("$e", &written);
            let shown = insert
                .replace("\\{", "{")
                .replace("\\}", "}")
                .replace("${0}", "")
                .replace("\n\t", " ")
                .replace('\n', " ");
            let detail = strip_fields(&shown)
                .split(' ')
                .filter(|word| !word.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            self.offer(
                format!("x:{name}"),
                Completion {
                    label: name.to_string(),
                    kind: "snippet",
                    detail: Some(detail),
                    insert,
                    filter: name.to_string(),
                    deprecated: false,
                    start: Some(start),
                    snippet: true,
                    edits: Vec::new(),
                },
                None,
            );
        }
    }

    fn fits(&self, fits: &Fits, ty: Option<&TypeRef>, element: Option<&TypeRef>) -> bool {
        let Some(ty) = ty else {
            // Unknown: only what fits any expression, and the checks of a value.
            return matches!(fits, Fits::Any | Fits::Reference);
        };
        match fits {
            Fits::Any => true,
            Fits::Boolean => match ty {
                TypeRef::Primitive(Primitive::Boolean) => true,
                TypeRef::Class(class) => class.name == "java.lang.Boolean",
                _ => false,
            },
            Fits::Reference => matches!(
                ty,
                TypeRef::Class(_) | TypeRef::Array(_) | TypeRef::Variable(_)
            ),
            Fits::Iterable => element.is_some(),
            Fits::Indexed => matches!(ty, TypeRef::Array(_)),
            Fits::Throwable => {
                matches!(ty, TypeRef::Class(class) if is_a(&self.reader, &class.name, THROWABLE))
            }
        }
    }

    /// The type of what a `for` over a value of type `ty` gives: an array's element, or the
    /// type argument of an `Iterable` of one (`var` where it is not written).
    fn element(&self, ty: &TypeRef) -> Option<TypeRef> {
        match ty {
            TypeRef::Array(element) => Some((**element).clone()),
            TypeRef::Class(class) if is_a(&self.reader, &class.name, ITERABLE) => {
                Some(match class.arguments.as_slice() {
                    [TypeArgument::Type(t) | TypeArgument::Extends(t)] => t.clone(),
                    _ => TypeRef::Unknown,
                })
            }
            _ => None,
        }
        .map(|ty| match ty {
            TypeRef::Unknown => TypeRef::Variable("var".to_string()),
            ty => ty,
        })
    }
}

/// `text` written in a template: its braces are not fields.
fn escape(text: &str) -> String {
    text.replace('{', "\\{").replace('}', "\\}")
}

/// A template's text with each field's default in place of the field.
fn strip_fields(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("${") {
        out.push_str(&rest[..at]);
        let field = &rest[at + 2..];
        let Some(end) = field.find('}') else {
            out.push_str(&rest[at..]);
            return out;
        };
        out.push_str(
            field[..end]
                .split_once(':')
                .map_or("", |(_, default)| default),
        );
        rest = &field[end + 1..];
    }
    out.push_str(rest);
    out
}

/// A name for a variable holding `text`, of type `ty`: a getter's property, else the type's
/// simple name with a small first letter (`items` for `getItems()`, `item` for an `Item`).
fn suggested_name(ty: Option<&TypeRef>, text: &str) -> String {
    let called = text
        .rsplit_once('.')
        .map_or(text, |(_, last)| last)
        .split('(')
        .next()
        .unwrap_or("");
    let from_call = ["get", "is", "to", "as"].iter().find_map(|prefix| {
        called
            .strip_prefix(prefix)
            .filter(|rest| rest.starts_with(|c: char| c.is_ascii_uppercase()))
    });
    let base = match (from_call, ty) {
        (Some(property), _) => property.to_string(),
        (None, Some(TypeRef::Class(class))) => class
            .name
            .rsplit(['.', '$'])
            .next()
            .unwrap_or("value")
            .to_string(),
        (None, Some(TypeRef::Array(_))) => "array".to_string(),
        _ => "value".to_string(),
    };
    let mut chars = base.chars();
    let name = match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect::<String>(),
        None => "value".to_string(),
    };
    if KEYWORDS.contains(&name.as_str()) {
        "value".to_string()
    } else {
        name
    }
}
