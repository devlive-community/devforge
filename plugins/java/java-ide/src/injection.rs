//! Pieces of other languages in a Java file, where injectors ask for them (see the platform's
//! point `languageInjector`). The places a Java file offers:
//!
//! - `annotation`: the strings of an annotation's element, `pattern` naming both as
//!   `<annotation's binary name>#<element>` (`#value` when left out), such as
//!   `org.springframework.data.jpa.repository.Query#value`. An annotation is the one named when
//!   written by that name, or by its simple name imported, imported on demand, or of the file's
//!   package. The pieces are the string literals of the element's value, inside their quotes,
//!   and the bodies of its text blocks, one after another, escapes as written. A pattern ending
//!   in `!<flag>` (`...Query#value!nativeQuery`) leaves out the annotations whose element
//!   `flag` is written `true`; one ending in `?<flag>` takes only those. The strings of an
//!   array (`{"a", "b"}`) have a space between them.
//! - `string`: strings of the code, outside annotations, whose text reads like `pattern`: `*`
//!   stands for any run of characters, white space of any length is one space, and the case is
//!   not looked at, but the text's first word has to be in one case (`Select a file from the
//!   list` is no query). Strings put together with `+` are one text. A pattern ending in
//!   `!<name>,<name>` leaves out what is passed to methods of these names.

use devforge_java_syntax::kinds::{
    ANNOTATION, ARGUMENTS, BINARY_EXPR, ELEMENT_ARRAY, IMPORT_DECL, LITERAL, METHOD_CALL, NAME,
    PACKAGE_DECL, PAREN_EXPR, STRING_LITERAL, TEXT_BLOCK,
};
use devforge_java_syntax::{AstNode, nodes};
use devforge_syntax::{NodeOrToken, SyntaxNode, SyntaxToken};
use serde::{Deserialize, Serialize};

use crate::Span;

/// What an injector asks of the file.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Injector {
    pub language: String,
    pub place: String,
    #[serde(default)]
    pub pattern: Option<String>,
}

/// A piece of another language: the text of `pieces`, one after another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Injection {
    pub language: String,
    pub pieces: Vec<Span>,
    /// What stands between two pieces.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub separator: &'static str,
}

/// `node`'s text without whitespace and comments: a name as written.
fn written(node: &SyntaxNode) -> String {
    node.descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .filter(|t| !crate::is_trivia(t.kind()))
        .map(|t| t.text().to_string())
        .collect()
}

/// The names a file brings in: its package, single-type imports and on-demand imports.
#[derive(Debug, Default)]
struct Imports {
    package: String,
    single: Vec<String>,
    on_demand: Vec<String>,
}

impl Imports {
    fn of(root: &SyntaxNode) -> Self {
        let mut imports = Self::default();
        for node in root.children() {
            match node.kind() {
                PACKAGE_DECL => {
                    imports.package = written(&node)
                        .trim_start_matches("package")
                        .trim_end_matches(';')
                        .to_string();
                }
                IMPORT_DECL => {
                    let text = written(&node);
                    if text.starts_with("importstatic") {
                        continue;
                    }
                    let name = text.trim_start_matches("import").trim_end_matches(';');
                    match name.strip_suffix(".*") {
                        Some(package) => imports.on_demand.push(package.to_string()),
                        None => imports.single.push(name.to_string()),
                    }
                }
                _ => {}
            }
        }
        imports
    }

    /// Whether `written` (an annotation's name as written) names `wanted`.
    fn names(&self, written: &str, wanted: &str) -> bool {
        if written == wanted {
            return true;
        }
        let (package, simple) = wanted.rsplit_once('.').unwrap_or(("", wanted));
        if written != simple {
            // Written qualified: an import of an outer class is not followed.
            return false;
        }
        let imported = |name: &String| name.rsplit('.').next() == Some(simple);
        match self.single.iter().find(|n| imported(n)) {
            Some(name) => name == wanted,
            None => self.package == package || self.on_demand.iter().any(|p| p == package),
        }
    }
}

/// The string pieces of `value`, an element value.
fn pieces(value: &SyntaxNode) -> Vec<Span> {
    value
        .descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .filter_map(|token| piece(&token))
        .collect()
}

fn piece(token: &SyntaxToken) -> Option<Span> {
    let text = token.text();
    let start = token.text_range().start().raw();
    let len = u32::try_from(text.len()).ok()?;
    match token.kind() {
        STRING_LITERAL => {
            let closed = text.len() >= 2 && text.ends_with('"');
            Some(Span {
                start: start + 1,
                end: start + len - u32::from(closed),
            })
        }
        TEXT_BLOCK => {
            // After the opening line, up to the closing quotes.
            let body = u32::try_from(text.find('\n')? + 1).ok()?;
            let closed = text.len() >= 6 && text.ends_with("\"\"\"");
            Some(Span {
                start: start + body,
                end: start + len - if closed { 3 } else { 0 },
            })
        }
        _ => None,
    }
    .filter(|span| span.start <= span.end)
}

/// The injections `injectors` ask for in the tree `root`.
pub fn injections(root: &SyntaxNode, injectors: &[Injector]) -> Vec<Injection> {
    let mut found = in_annotations(root, injectors);
    found.extend(in_strings(root, injectors));
    found
}

/// An element of an annotation and whether it has to be `true`.
type Flag<'a> = (&'a str, bool);

/// The flag an annotation's pattern asks about, and what it has to be.
fn flag(pattern: &str) -> (&str, Option<Flag<'_>>) {
    match pattern.split_once(['!', '?']) {
        Some((rest, flag)) => (rest, Some((flag, pattern[rest.len()..].starts_with('?')))),
        None => (pattern, None),
    }
}

fn in_annotations(root: &SyntaxNode, injectors: &[Injector]) -> Vec<Injection> {
    let wanted: Vec<(&Injector, &str, &str, Option<Flag<'_>>)> = injectors
        .iter()
        .filter(|i| i.place == "annotation")
        .filter_map(|i| {
            let pattern = i.pattern.as_deref()?;
            let (pattern, when) = flag(pattern);
            let (name, element) = pattern.split_once('#').unwrap_or((pattern, "value"));
            Some((i, name, element, when))
        })
        .collect();
    if wanted.is_empty() {
        return Vec::new();
    }
    let imports = Imports::of(root);
    let mut out = Vec::new();
    for annotation in root.descendants().filter_map(nodes::Annotation::cast) {
        let Some(name) = annotation.qualified_name().map(|n| written(n.syntax())) else {
            continue;
        };
        let args: Vec<nodes::AnnotationArg> = annotation
            .annotation_args()
            .map(|a| a.annotation_args().collect())
            .unwrap_or_default();
        let flagged = |flag: &str| {
            args.iter().any(|arg| {
                arg.name().is_some_and(|n| written(n.syntax()) == flag)
                    && arg
                        .element_value()
                        .is_some_and(|v| written(v.syntax()) == "true")
            })
        };
        for (injector, wanted_name, element, when) in &wanted {
            if !imports.names(&name, wanted_name)
                || when.is_some_and(|(flag, set)| flagged(flag) != set)
            {
                continue;
            }
            for arg in &args {
                // `name = value`, or the value alone for `value`.
                let named = arg.name().map(|n| written(n.syntax()));
                if named.as_deref().unwrap_or("value") != *element {
                    continue;
                }
                let Some(value) = arg.element_value() else {
                    continue;
                };
                let array = value.syntax().kind() == ELEMENT_ARRAY
                    || value.syntax().children().any(|c| c.kind() == ELEMENT_ARRAY);
                let pieces = pieces(value.syntax());
                if !pieces.is_empty() {
                    out.push(Injection {
                        language: injector.language.clone(),
                        pieces,
                        separator: if array { " " } else { "" },
                    });
                }
            }
        }
    }
    out
}

/// The strings `expression` puts together, in order; nothing of what it calls.
fn put_together(expression: &SyntaxNode, out: &mut Vec<SyntaxToken>) {
    match expression.kind() {
        LITERAL => out.extend(
            crate::child_tokens(expression)
                .filter(|t| matches!(t.kind(), STRING_LITERAL | TEXT_BLOCK)),
        ),
        BINARY_EXPR | PAREN_EXPR => {
            for child in expression.children() {
                put_together(&child, out);
            }
        }
        _ => {}
    }
}

/// `text` as written in a string, in lower case, with escapes and runs of white space as one
/// space.
fn plain(text: &str) -> String {
    let text = ["\\n", "\\r", "\\t"]
        .iter()
        .fold(text.to_lowercase(), |text, escape| {
            text.replace(escape, " ")
        });
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether `text` matches `pattern`, in which `*` stands for any run of characters.
fn matches(pattern: &str, text: &str) -> bool {
    let Some((first, rest)) = pattern.split_once('*') else {
        return pattern == text;
    };
    let Some(text) = text.strip_prefix(first) else {
        return false;
    };
    text.char_indices()
        .map(|(at, _)| &text[at..])
        .chain([""])
        .any(|text| rest.is_empty() || matches(rest, text))
}

fn in_strings(root: &SyntaxNode, injectors: &[Injector]) -> Vec<Injection> {
    let wanted: Vec<(&Injector, String, Vec<&str>)> = injectors
        .iter()
        .filter(|i| i.place == "string")
        .filter_map(|i| {
            let pattern = i.pattern.as_deref()?;
            let (pattern, methods) = pattern.split_once('!').unwrap_or((pattern, ""));
            Some((i, plain(pattern), methods.split(',').collect()))
        })
        .collect();
    let mut out = Vec::new();
    if wanted.is_empty() {
        return out;
    }
    let mut done = 0;
    for literal in root.descendants().filter(|n| n.kind() == LITERAL) {
        // The whole of `"a" + b + "c"` is read at its first string.
        if literal.text_range().start().raw() < done {
            continue;
        }
        let mut whole = literal;
        while let Some(parent) = whole
            .parent()
            .filter(|p| matches!(p.kind(), BINARY_EXPR | PAREN_EXPR))
        {
            whole = parent;
        }
        let mut strings = Vec::new();
        put_together(&whole, &mut strings);
        let pieces: Vec<Span> = strings.iter().filter_map(piece).collect();
        let Some(last) = pieces.last() else {
            continue;
        };
        done = last.end;
        let text: String = strings
            .iter()
            .zip(&pieces)
            .filter_map(|(token, piece)| {
                let from = piece.start - token.text_range().start().raw();
                let to = piece.end - token.text_range().start().raw();
                token
                    .text()
                    .get(from as usize..to as usize)
                    .map(str::to_string)
            })
            .collect();
        let first = text.split_whitespace().next().unwrap_or_default();
        if first.chars().any(char::is_lowercase) && first.chars().any(char::is_uppercase) {
            continue;
        }
        let text = plain(&text);
        let called = whole
            .parent()
            .filter(|p| p.kind() == ARGUMENTS)
            .and_then(|p| p.parent())
            .filter(|p| p.kind() == METHOD_CALL)
            .and_then(|call| call.children().find(|c| c.kind() == NAME))
            .map(|name| written(&name));
        let Some((injector, ..)) = wanted.iter().find(|(_, pattern, methods)| {
            matches(pattern, &text)
                && !called
                    .as_deref()
                    .is_some_and(|name| methods.contains(&name))
        }) else {
            continue;
        };
        if whole.ancestors().any(|n| n.kind() == ANNOTATION) {
            continue;
        }
        out.push(Injection {
            language: injector.language.clone(),
            pieces,
            separator: "",
        });
    }
    out
}

#[cfg(test)]
#[path = "injection_test.rs"]
mod tests;
