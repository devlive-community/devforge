//! Laying out an XML file: an element a line, indented by its depth. White space can be part
//! of what an element says, so an element that holds text, references or CDATA, one with
//! nothing in it but white space, one with `xml:space="preserve"` and the `text` of a drawing
//! stay as they are written, all they hold included. Comments, processing instructions and
//! the document type are kept to the letter; up to two empty lines in a row are kept.
//!
//! Attributes stay on the lines they are on: those of further lines stand below the first
//! one, or one level in when the first has a line of its own.
//!
//! It only ever changes white space between markup, and checks that it did.

use devforge_syntax::SyntaxKind;
use devforge_xml_syntax::kinds::{
    ATTR_VALUE, CDATA, CHAR_REF, COMMENT, DOCTYPE, EMPTY_TAG_CLOSE, END_TAG_OPEN, ENTITY_REF, EQ,
    L_ANGLE, NAME, PI, R_ANGLE, TEXT, WHITESPACE,
};

/// The most line breaks in a row: two empty lines.
const MAX_BREAKS: usize = 3;

/// Why a text was not formatted: a message of the XML plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Declined {
    /// The text is not well-formed.
    SyntaxErrors,
    /// More than white space would have changed: a fault of the formatter.
    Unsafe,
}

impl Declined {
    pub fn key(self) -> &'static str {
        match self {
            Declined::SyntaxErrors => "xml.format.syntax-errors",
            Declined::Unsafe => "xml.format.unsafe",
        }
    }
}

#[derive(Clone, Copy)]
struct Token<'a> {
    kind: SyntaxKind,
    text: &'a str,
    start: usize,
}

/// `text` laid out with `indent` spaces a level.
pub fn format(text: &str, indent: usize) -> Result<String, Declined> {
    if !devforge_xml_parser::parse(text).errors.is_empty() {
        return Err(Declined::SyntaxErrors);
    }
    let tokens = tokens(text);
    let elements = elements(&tokens)?;
    if tokens.iter().all(|t| t.kind == WHITESPACE) {
        return Ok(text.to_string());
    }
    let mut printer = Printer {
        text,
        tokens: &tokens,
        elements: &elements,
        indent,
        end: if text.contains("\r\n") { "\r\n" } else { "\n" },
        depth: 0,
        out: String::with_capacity(text.len()),
    };
    printer.document();
    let formatted = printer.out;
    let said = |text| {
        self::tokens(text)
            .into_iter()
            .filter(|t| t.kind != WHITESPACE)
            .map(|t| (t.kind, t.text))
            .collect::<Vec<_>>()
    };
    if said(text) == said(&formatted) {
        Ok(formatted)
    } else {
        Err(Declined::Unsafe)
    }
}

fn tokens(text: &str) -> Vec<Token<'_>> {
    let lexed = devforge_xml_parser::lex(text);
    (0..lexed.len())
        .map(|i| Token {
            kind: lexed.kind(i),
            text: lexed.token_text(i),
            start: lexed.range(i).start().into(),
        })
        .collect()
}

/// An element with an end tag, found by its start tag's first token.
#[derive(Clone, Copy)]
struct Element {
    /// The first token of its end tag.
    close: usize,
    /// Whether what it holds stays as it is written.
    verbatim: bool,
}

/// The elements with end tags, by their first tokens.
fn elements(tokens: &[Token<'_>]) -> Result<Vec<Option<Element>>, Declined> {
    struct Open<'a> {
        at: usize,
        name: &'a str,
        /// It holds text, or says that its white space counts.
        verbatim: bool,
        children: bool,
        /// Where its content starts, in tokens.
        content: usize,
    }
    let mut elements = vec![None; tokens.len()];
    let mut open: Vec<Open<'_>> = Vec::new();
    let mut at = 0;
    while at < tokens.len() {
        let kind = tokens[at].kind;
        if kind == L_ANGLE {
            if let Some(parent) = open.last_mut() {
                parent.children = true;
            }
            let end = tag_end(tokens, at)?;
            if tokens[end].kind == R_ANGLE {
                let tag = &tokens[at..end];
                let name = tag_name(tag)?;
                open.push(Open {
                    at,
                    name,
                    verbatim: name == "text" || preserves(tag),
                    children: false,
                    content: end + 1,
                });
            }
            at = end;
        } else if kind == END_TAG_OPEN {
            let end = tag_end(tokens, at)?;
            let element = open.pop().ok_or(Declined::SyntaxErrors)?;
            if tag_name(&tokens[at..end])? != element.name {
                return Err(Declined::SyntaxErrors);
            }
            // With no elements in it, what it holds is white space and comments at most.
            let small = !element.children
                && !tokens[element.content..at]
                    .iter()
                    .any(|t| t.kind == COMMENT && t.text.contains('\n'))
                && (tokens[element.content..at]
                    .iter()
                    .all(|t| t.kind == WHITESPACE)
                    || !tokens[element.content..at]
                        .iter()
                        .any(|t| t.text.contains('\n')));
            elements[element.at] = Some(Element {
                close: at,
                verbatim: element.verbatim || small,
            });
            at = end;
        } else if matches!(kind, TEXT | ENTITY_REF | CHAR_REF | CDATA) {
            // Text outside the root element is no XML.
            open.last_mut().ok_or(Declined::SyntaxErrors)?.verbatim = true;
        }
        at += 1;
    }
    if open.is_empty() {
        Ok(elements)
    } else {
        Err(Declined::SyntaxErrors)
    }
}

/// The token that ends the tag starting at `at`.
fn tag_end(tokens: &[Token<'_>], at: usize) -> Result<usize, Declined> {
    tokens[at..]
        .iter()
        .position(|t| t.kind == R_ANGLE || t.kind == EMPTY_TAG_CLOSE)
        .map(|n| at + n)
        .ok_or(Declined::SyntaxErrors)
}

fn tag_name<'a>(tag: &[Token<'a>]) -> Result<&'a str, Declined> {
    tag.iter()
        .find(|t| t.kind == NAME)
        .map(|t| t.text)
        .ok_or(Declined::SyntaxErrors)
}

fn preserves(tag: &[Token<'_>]) -> bool {
    let mut name = "";
    tag.iter().any(|t| {
        if t.kind == NAME {
            name = t.text;
        }
        t.kind == ATTR_VALUE && name == "xml:space" && t.text.contains("preserve")
    })
}

struct Printer<'a> {
    text: &'a str,
    tokens: &'a [Token<'a>],
    elements: &'a [Option<Element>],
    indent: usize,
    end: &'static str,
    depth: usize,
    out: String,
}

impl Printer<'_> {
    fn document(&mut self) {
        let tokens = self.tokens;
        // The line breaks since the last markup, and whether that opened an element.
        let mut breaks = 0;
        let mut opened = true;
        let mut at = 0;
        if self.text.starts_with('\u{feff}') {
            self.out.push('\u{feff}');
        }
        let start = self.out.len();
        while at < tokens.len() {
            let token = tokens[at];
            if token.kind == WHITESPACE {
                breaks = token.text.matches('\n').count();
                at += 1;
                continue;
            }
            let most = if opened { 1 } else { MAX_BREAKS };
            opened = false;
            if token.kind == END_TAG_OPEN {
                self.depth -= 1;
                self.line(1);
                at = self.end_tag(at);
            } else {
                if self.out.len() > start {
                    if token.kind == COMMENT && breaks == 0 {
                        self.out.push(' ');
                    } else {
                        self.line(breaks.clamp(1, most));
                    }
                }
                if token.kind == L_ANGLE {
                    let element = self.elements[at];
                    let content = self.start_tag(at);
                    at = match element {
                        Some(element) if element.verbatim => {
                            let from = self.offset(content);
                            let to = self.offset(element.close);
                            self.out.push_str(&self.text[from..to]);
                            self.end_tag(element.close)
                        }
                        Some(_) => {
                            self.depth += 1;
                            opened = true;
                            content
                        }
                        None => content,
                    };
                } else {
                    debug_assert!(matches!(token.kind, COMMENT | PI | DOCTYPE));
                    self.out.push_str(token.text);
                    at += 1;
                }
            }
            breaks = 0;
        }
        self.out.push_str(self.end);
    }

    fn offset(&self, token: usize) -> usize {
        self.tokens.get(token).map_or(self.text.len(), |t| t.start)
    }

    fn line(&mut self, breaks: usize) {
        for _ in 0..breaks {
            self.out.push_str(self.end);
        }
        self.spaces(self.depth * self.indent);
    }

    fn spaces(&mut self, n: usize) {
        self.out.extend(std::iter::repeat_n(' ', n));
    }

    /// Prints the start tag at `at`; answers the token after it.
    fn start_tag(&mut self, mut at: usize) -> usize {
        let own = self.depth * self.indent;
        // The column attributes on lines of their own stand at, once the first one is seen.
        let mut column = None;
        let mut named = false;
        let mut width = 0;
        let (mut space, mut breaks) = (false, false);
        loop {
            let token = self.tokens[at];
            at += 1;
            match token.kind {
                WHITESPACE => {
                    space = true;
                    breaks = token.text.contains('\n');
                    continue;
                }
                NAME if !named => {
                    named = true;
                    width = token.text.chars().count();
                }
                NAME => {
                    let first = if breaks {
                        own + self.indent
                    } else {
                        own + 1 + width + 1
                    };
                    let column = *column.get_or_insert(first);
                    if breaks {
                        self.out.push_str(self.end);
                        self.spaces(column);
                    } else {
                        self.out.push(' ');
                    }
                }
                EMPTY_TAG_CLOSE if space => self.out.push(' '),
                _ => debug_assert!(matches!(
                    token.kind,
                    L_ANGLE | EQ | ATTR_VALUE | R_ANGLE | EMPTY_TAG_CLOSE
                )),
            }
            self.out.push_str(token.text);
            (space, breaks) = (false, false);
            if token.kind == R_ANGLE || token.kind == EMPTY_TAG_CLOSE {
                return at;
            }
        }
    }

    /// Prints the end tag at `at`; answers the token after it.
    fn end_tag(&mut self, mut at: usize) -> usize {
        loop {
            let token = self.tokens[at];
            at += 1;
            if token.kind != WHITESPACE {
                self.out.push_str(token.text);
            }
            if token.kind == R_ANGLE {
                return at;
            }
        }
    }
}

#[cfg(test)]
#[path = "format_test.rs"]
mod tests;
