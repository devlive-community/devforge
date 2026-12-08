//! A tolerant XML reader: it never gives up, reading whatever follows a mistake as well as it
//! can, and says what was wrong. It knows elements, attributes, comments, CDATA sections,
//! processing instructions and the document type declaration; it does not check names against
//! the XML grammar, resolve entities or read a DTD.
//!
//! Every offset is a byte offset into the text, on a character boundary: the reader only stops
//! at ASCII characters.

use std::ops::Range;

/// One element as read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    pub name: String,
    /// The `<`.
    pub start: usize,
    /// The name in the start tag.
    pub name_span: Range<usize>,
    /// Just past the start tag's `>` (or where the start tag broke off).
    pub open_end: usize,
    /// The end tag: from its `<` to past its `>`, and its name; `None` for an empty-element
    /// tag (`<a/>`) or one that is never closed.
    pub close: Option<Close>,
    /// Just past the element.
    pub end: usize,
    pub self_closing: bool,
    pub attributes: Vec<Attribute>,
    pub children: Vec<Element>,
    /// The text directly inside, trimmed, when the element holds nothing else.
    pub text: Option<Range<usize>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Close {
    pub span: Range<usize>,
    pub name_span: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attribute {
    pub name: String,
    pub name_span: Range<usize>,
    /// The value with its quotes, if it has one.
    pub value_span: Option<Range<usize>>,
}

impl Attribute {
    /// The whole attribute, name to closing quote.
    pub fn span(&self) -> Range<usize> {
        let end = self
            .value_span
            .as_ref()
            .map_or(self.name_span.end, |v| v.end);
        self.name_span.start..end
    }
}

/// A comment, CDATA section, processing instruction or document type declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Markup {
    pub kind: MarkupKind,
    pub span: Range<usize>,
    /// The part between the delimiters.
    pub inner: Range<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkupKind {
    Comment,
    Cdata,
    Instruction,
    Doctype,
}

/// What is wrong, as a key of the plugin's messages and its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub span: Range<usize>,
    pub key: &'static str,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Document {
    /// The elements at the top, normally one.
    pub roots: Vec<Element>,
    pub markup: Vec<Markup>,
    pub problems: Vec<Problem>,
}

/// Whether `byte` ends a name.
fn ends_name(byte: u8) -> bool {
    byte.is_ascii_whitespace() || matches!(byte, b'<' | b'>' | b'/' | b'=' | b'"' | b'\'' | b'?')
}

struct Reader<'a> {
    text: &'a str,
    bytes: &'a [u8],
    pos: usize,
    /// Open elements, innermost last; each knows whether it held anything but text.
    stack: Vec<(Element, bool)>,
    document: Document,
}

impl<'a> Reader<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            bytes: text.as_bytes(),
            pos: 0,
            stack: Vec::new(),
            document: Document::default(),
        }
    }

    fn at(&self, prefix: &str) -> bool {
        self.bytes[self.pos..].starts_with(prefix.as_bytes())
    }

    fn find(&self, from: usize, needle: &str) -> Option<usize> {
        self.text[from..].find(needle).map(|i| from + i)
    }

    fn skip_space(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn name(&mut self) -> Range<usize> {
        let start = self.pos;
        while self.pos < self.bytes.len() && !ends_name(self.bytes[self.pos]) {
            self.pos += 1;
        }
        start..self.pos
    }

    fn problem(&mut self, span: Range<usize>, key: &'static str, name: Option<&str>) {
        self.document.problems.push(Problem {
            span,
            key,
            name: name.map(str::to_string),
        });
    }

    /// Something other than text sits inside the innermost open element.
    fn mark_mixed(&mut self) {
        if let Some((_, mixed)) = self.stack.last_mut() {
            *mixed = true;
        }
    }

    fn read(mut self) -> Document {
        let len = self.bytes.len();
        while self.pos < len {
            let Some(next) = self.find(self.pos, "<") else {
                self.text_until(len);
                break;
            };
            self.text_until(next);
            self.pos = next;
            if self.at("<!--") {
                self.markup(
                    MarkupKind::Comment,
                    "<!--",
                    "-->",
                    "xml.comment-unterminated",
                );
            } else if self.at("<![CDATA[") {
                self.markup(
                    MarkupKind::Cdata,
                    "<![CDATA[",
                    "]]>",
                    "xml.cdata-unterminated",
                );
            } else if self.at("<?") {
                self.markup(
                    MarkupKind::Instruction,
                    "<?",
                    "?>",
                    "xml.instruction-unterminated",
                );
            } else if self.at("<!") {
                self.doctype();
            } else if self.at("</") {
                self.end_tag();
            } else {
                self.start_tag();
            }
        }
        while let Some((mut element, mixed)) = self.stack.pop() {
            self.problem(
                element.name_span.clone(),
                "xml.unclosed",
                Some(&element.name.clone()),
            );
            element.end = len;
            self.finish(element, mixed);
        }
        if self.document.roots.len() > 1 {
            let extra = self.document.roots[1].name_span.clone();
            self.problem(extra, "xml.multiple-roots", None);
        }
        self.document
    }

    /// Text up to `end`: it is kept as the innermost element's if it has nothing else.
    fn text_until(&mut self, end: usize) {
        let raw = &self.text[self.pos..end];
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        let start = self.pos + (raw.len() - raw.trim_start().len());
        match self.stack.last_mut() {
            Some((element, mixed)) => {
                if element.text.is_some() {
                    *mixed = true;
                } else {
                    element.text = Some(start..start + trimmed.len());
                }
            }
            None => {
                let span = start..start + trimmed.len();
                self.problem(span, "xml.text-outside-root", None);
            }
        }
    }

    fn markup(&mut self, kind: MarkupKind, open: &str, close: &str, unterminated: &'static str) {
        let start = self.pos;
        let inner_start = start + open.len();
        let (inner_end, end) = match self.find(inner_start, close) {
            Some(at) => (at, at + close.len()),
            None => {
                self.problem(start..start + open.len(), unterminated, None);
                (self.bytes.len(), self.bytes.len())
            }
        };
        self.pos = end;
        if kind != MarkupKind::Comment {
            self.mark_mixed();
        }
        self.document.markup.push(Markup {
            kind,
            span: start..end,
            inner: inner_start..inner_end,
        });
    }

    /// `<!DOCTYPE …>` and other declarations, with an internal subset in brackets.
    fn doctype(&mut self) {
        let start = self.pos;
        let mut depth = 0_usize;
        let mut quote: Option<u8> = None;
        let mut at = start + 2;
        let end = loop {
            let Some(&byte) = self.bytes.get(at) else {
                self.problem(start..start + 2, "xml.declaration-unterminated", None);
                break self.bytes.len();
            };
            match (quote, byte) {
                (Some(q), b) if b == q => quote = None,
                (Some(_), _) => {}
                (None, b'"' | b'\'') => quote = Some(byte),
                (None, b'[') => depth += 1,
                (None, b']') => depth = depth.saturating_sub(1),
                (None, b'>') if depth == 0 => break at + 1,
                _ => {}
            }
            at += 1;
        };
        self.pos = end;
        self.document.markup.push(Markup {
            kind: MarkupKind::Doctype,
            span: start..end,
            inner: (start + 2)..end.saturating_sub(1).max(start + 2),
        });
    }

    fn start_tag(&mut self) {
        let start = self.pos;
        self.pos += 1;
        let name_span = self.name();
        if name_span.is_empty() {
            self.problem(start..start + 1, "xml.name-expected", None);
            return;
        }
        let name = self.text[name_span.clone()].to_string();
        let mut attributes: Vec<Attribute> = Vec::new();
        let mut self_closing = false;
        let open_end = loop {
            self.skip_space();
            if self.pos >= self.bytes.len() || self.bytes[self.pos] == b'<' {
                self.problem(name_span.clone(), "xml.tag-unterminated", Some(&name));
                break self.pos;
            }
            if self.at("/>") {
                self_closing = true;
                break self.pos + 2;
            }
            if self.bytes[self.pos] == b'>' {
                break self.pos + 1;
            }
            let attribute_name = self.name();
            if attribute_name.is_empty() {
                let at = self.pos;
                self.problem(at..at + 1, "xml.unexpected-character", None);
                self.pos += 1;
                continue;
            }
            let attribute = self.attribute(attribute_name);
            if attributes.iter().any(|a| a.name == attribute.name) {
                self.problem(
                    attribute.name_span.clone(),
                    "xml.duplicate-attribute",
                    Some(&attribute.name.clone()),
                );
            }
            attributes.push(attribute);
        };
        self.pos = open_end;
        self.mark_mixed();
        let element = Element {
            name,
            start,
            name_span,
            open_end,
            close: None,
            end: open_end,
            self_closing,
            attributes,
            children: Vec::new(),
            text: None,
        };
        if self_closing {
            self.finish(element, false);
        } else {
            self.stack.push((element, false));
        }
    }

    fn attribute(&mut self, name_span: Range<usize>) -> Attribute {
        let name = self.text[name_span.clone()].to_string();
        let after_name = self.pos;
        self.skip_space();
        if self.pos >= self.bytes.len() || self.bytes[self.pos] != b'=' {
            self.pos = after_name;
            self.problem(
                name_span.clone(),
                "xml.attribute-value-missing",
                Some(&name),
            );
            return Attribute {
                name,
                name_span,
                value_span: None,
            };
        }
        self.pos += 1;
        self.skip_space();
        let quote = self.bytes.get(self.pos).copied();
        if !matches!(quote, Some(b'"' | b'\'')) {
            // An unquoted value is passed over as a whole.
            while let Some(&byte) = self.bytes.get(self.pos) {
                if byte.is_ascii_whitespace() || matches!(byte, b'>' | b'<') || self.at("/>") {
                    break;
                }
                self.pos += 1;
            }
            self.problem(
                name_span.clone(),
                "xml.attribute-value-missing",
                Some(&name),
            );
            return Attribute {
                name,
                name_span,
                value_span: None,
            };
        }
        let open = self.pos;
        let quote = if quote == Some(b'"') { "\"" } else { "'" };
        let end = match self.find(open + 1, quote) {
            Some(at) => at + 1,
            None => {
                self.problem(open..open + 1, "xml.attribute-unterminated", Some(&name));
                self.bytes.len()
            }
        };
        self.pos = end;
        Attribute {
            name,
            name_span,
            value_span: Some(open..end),
        }
    }

    fn end_tag(&mut self) {
        let start = self.pos;
        self.pos += 2;
        let name_span = self.name();
        let name = self.text[name_span.clone()].to_string();
        self.skip_space();
        let end = if self.bytes.get(self.pos) == Some(&b'>') {
            self.pos + 1
        } else {
            self.problem(start..name_span.end, "xml.tag-unterminated", Some(&name));
            self.pos
        };
        self.pos = end;
        let close = Close {
            span: start..end,
            name_span: name_span.clone(),
        };
        let Some(depth) = self.stack.iter().rposition(|(e, _)| e.name == name) else {
            let span = if name_span.is_empty() {
                start..end
            } else {
                name_span
            };
            self.problem(span, "xml.unexpected-close", Some(&name));
            return;
        };
        while self.stack.len() > depth + 1 {
            let (mut inner, mixed) = self.stack.pop().expect("deeper than depth");
            self.problem(
                inner.name_span.clone(),
                "xml.unclosed",
                Some(&inner.name.clone()),
            );
            inner.end = start;
            self.finish(inner, mixed);
        }
        let (mut element, mixed) = self.stack.pop().expect("found at depth");
        element.end = end;
        element.close = Some(close);
        self.finish(element, mixed);
    }

    /// Hangs a read element under its parent, or among the roots.
    fn finish(&mut self, mut element: Element, mixed: bool) {
        if mixed {
            element.text = None;
        }
        match self.stack.last_mut() {
            Some((parent, _)) => parent.children.push(element),
            None => self.document.roots.push(element),
        }
    }
}

/// Reads `text`.
pub fn parse(text: &str) -> Document {
    Reader::new(text).read()
}

#[cfg(test)]
#[path = "parse_test.rs"]
mod tests;
