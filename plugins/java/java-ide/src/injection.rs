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
//!   `flag` is written `true`.

use devforge_java_syntax::kinds::{IMPORT_DECL, PACKAGE_DECL, STRING_LITERAL, TEXT_BLOCK};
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
    let wanted: Vec<(&Injector, &str, &str, Option<&str>)> = injectors
        .iter()
        .filter(|i| i.place == "annotation")
        .filter_map(|i| {
            let pattern = i.pattern.as_deref()?;
            let (pattern, unless) = match pattern.split_once('!') {
                Some((pattern, flag)) => (pattern, Some(flag)),
                None => (pattern, None),
            };
            let (name, element) = pattern.split_once('#').unwrap_or((pattern, "value"));
            Some((i, name, element, unless))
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
        for (injector, wanted_name, element, unless) in &wanted {
            if !imports.names(&name, wanted_name) || unless.is_some_and(flagged) {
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
                let pieces = pieces(value.syntax());
                if !pieces.is_empty() {
                    out.push(Injection {
                        language: injector.language.clone(),
                        pieces,
                    });
                }
            }
        }
    }
    out
}

#[cfg(test)]
#[path = "injection_test.rs"]
mod tests;
