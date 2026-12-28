//! What the editor shows of an XML file, read from its syntax tree in one walk: token colors,
//! folds, matching tag names, the outline, the ranges a selection grows through and problems.
//! All offsets are bytes; ranges go as `[start, end]`.

use std::collections::BTreeMap;

use devforge_syntax::{NodeOrToken, SyntaxNode, SyntaxToken, TextSize, WalkEvent};
use devforge_xml_syntax::kinds::{
    ATTR_VALUE, ATTRIBUTE, CDATA, CHAR_REF, COMMENT, DOCTYPE, ELEMENT, EMPTY_TAG, EMPTY_TAG_CLOSE,
    END_TAG, END_TAG_OPEN, ENTITY_REF, L_ANGLE, NAME, PI, R_ANGLE, START_TAG, TEXT, WHITESPACE,
};
use serde::Serialize;
use serde_json::Value;

/// The longest text shown next to an element in the outline.
const DETAIL_MAX: usize = 80;
/// Attributes that name an element, shown in the outline when it has no short text.
const NAMING_ATTRIBUTES: [&str; 3] = ["id", "name", "key"];

/// A range of bytes, sent as `[start, end]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(into = "(usize, usize)")]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl From<Span> for (usize, usize) {
    fn from(span: Span) -> Self {
        (span.start, span.end)
    }
}

impl Span {
    fn of(node_or_token: devforge_syntax::TextRange) -> Self {
        Self {
            start: node_or_token.start().into(),
            end: node_or_token.end().into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OutlineNode {
    pub name: String,
    pub detail: Option<String>,
    pub kind: &'static str,
    pub start: usize,
    pub end: usize,
    pub children: Vec<OutlineNode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pair {
    pub open: Span,
    pub close: Span,
}

/// Tokens of one style, as `[start, end, start, end, …]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Highlight {
    pub style: &'static str,
    pub spans: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Diagnostic {
    pub start: usize,
    pub end: usize,
    pub severity: &'static str,
    pub key: &'static str,
    pub params: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Structure {
    pub folds: Vec<Span>,
    pub outline: Vec<OutlineNode>,
    pub pairs: Vec<Pair>,
    pub ranges: Vec<Span>,
    pub diagnostics: Vec<Diagnostic>,
    pub highlights: Vec<Highlight>,
    /// Pieces of other languages, where injectors ask for them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub injections: Vec<Injection>,
}

/// The structure of `text`.
pub fn analyze(text: &str) -> Structure {
    analyze_with(text, &[])
}

/// [`analyze`], with the pieces of other languages `injectors` ask for.
pub fn analyze_with(text: &str, injectors: &[Injector]) -> Structure {
    let parse = devforge_xml_parser::parse(text);
    let root = parse.syntax();
    let mut reader = Reader {
        text,
        structure: Structure::default(),
        styles: BTreeMap::new(),
        outline: vec![Vec::new()],
    };
    for event in root.preorder_with_tokens() {
        match event {
            WalkEvent::Enter(NodeOrToken::Node(node)) => reader.enter(&node),
            WalkEvent::Leave(NodeOrToken::Node(node)) if node.kind() == ELEMENT => {
                reader.leave_element(&node);
            }
            WalkEvent::Enter(NodeOrToken::Token(token)) => reader.token(&token),
            WalkEvent::Leave(_) => {}
        }
    }
    let Reader {
        mut structure,
        styles,
        mut outline,
        ..
    } = reader;
    structure.outline = outline.pop().unwrap_or_default();
    structure.highlights = styles
        .into_iter()
        .map(|(style, spans)| Highlight { style, spans })
        .collect();
    // Elements and their content often cover the same text: each range is sent once.
    structure.ranges.sort_unstable();
    structure.ranges.dedup();
    structure.folds.sort_unstable();
    let mut diagnostics = problems(text, &root, &parse.errors);
    diagnostics.sort_by_key(|d| (d.start, d.end));
    structure.diagnostics = diagnostics;
    structure.injections = injections(&root, injectors);
    structure
}

struct Reader<'t> {
    text: &'t str,
    structure: Structure,
    styles: BTreeMap<&'static str, Vec<usize>>,
    /// The outline nodes of the elements open in the walk, innermost last.
    outline: Vec<Vec<OutlineNode>>,
}

impl Reader<'_> {
    fn multiline(&self, span: Span) -> bool {
        self.text[span.start..span.end].contains('\n')
    }

    fn enter(&mut self, node: &SyntaxNode) {
        match node.kind() {
            ELEMENT => {
                self.outline.push(Vec::new());
                self.element(node);
            }
            ATTRIBUTE => self.attribute(node),
            _ => {}
        }
    }

    fn element(&mut self, element: &SyntaxNode) {
        let whole = Span::of(element.text_range());
        self.structure.ranges.push(whole);
        let Some(tag) = element.first_child() else {
            return;
        };
        let name = name_of(&tag);
        if let Some(name) = &name {
            self.structure.ranges.push(Span::of(name.text_range()));
        }
        let end_tag = element.last_child().filter(|c| c.kind() == END_TAG);
        if tag.kind() == EMPTY_TAG {
            return;
        }
        let content_start: usize = tag.text_range().end().into();
        let content_end = end_tag
            .as_ref()
            .map_or(whole.end, |end| end.text_range().start().into());
        if content_start < content_end {
            let content = Span {
                start: content_start,
                end: content_end,
            };
            self.structure.ranges.push(content);
            let inner = trimmed(self.text, content);
            if inner.start < inner.end {
                self.structure.ranges.push(inner);
            }
        }
        if let (Some(open), Some(close)) = (&name, end_tag.as_ref().and_then(name_of)) {
            self.structure.pairs.push(Pair {
                open: Span::of(open.text_range()),
                close: Span::of(close.text_range()),
            });
        }
        // Folded, the start tag stays and the end tag follows it: `<a>…</a>`.
        let fold = Span {
            start: whole.start,
            end: content_end,
        };
        if self.multiline(fold) {
            self.structure.folds.push(fold);
        }
    }

    fn attribute(&mut self, attribute: &SyntaxNode) {
        self.structure.ranges.push(Span::of(attribute.text_range()));
        if let Some(value) = child_token(attribute, ATTR_VALUE) {
            let span = Span::of(value.text_range());
            self.structure.ranges.push(span);
            if span.end - span.start >= 2 {
                self.structure.ranges.push(Span {
                    start: span.start + 1,
                    end: span.end - 1,
                });
            }
        }
    }

    fn leave_element(&mut self, element: &SyntaxNode) {
        let children = self.outline.pop().unwrap_or_default();
        let Some(name) = element.first_child().as_ref().and_then(name_of) else {
            // Its children belong to the element around it.
            if let Some(parent) = self.outline.last_mut() {
                parent.extend(children);
            }
            return;
        };
        let range = element.text_range();
        let node = OutlineNode {
            name: name.text().to_string(),
            detail: detail(self.text, element),
            kind: "element",
            start: range.start().into(),
            end: range.end().into(),
            children,
        };
        if let Some(parent) = self.outline.last_mut() {
            parent.push(node);
        }
    }

    fn token(&mut self, token: &SyntaxToken) {
        let span = Span::of(token.text_range());
        let parent = token.parent().kind();
        let style = match token.kind() {
            NAME if parent == ATTRIBUTE => Some("property"),
            NAME | L_ANGLE | R_ANGLE | END_TAG_OPEN | EMPTY_TAG_CLOSE
                if matches!(parent, START_TAG | EMPTY_TAG | END_TAG) =>
            {
                Some("keyword")
            }
            ATTR_VALUE | CDATA => Some("string"),
            COMMENT => Some("comment"),
            ENTITY_REF | CHAR_REF => Some("constant"),
            PI | DOCTYPE => Some("annotation"),
            _ => None,
        };
        if let Some(style) = style {
            self.styles
                .entry(style)
                .or_default()
                .extend([span.start, span.end]);
        }
        let opener = match token.kind() {
            COMMENT => Some((4, 3)),
            CDATA => Some((9, 3)),
            PI => Some((2, 2)),
            DOCTYPE => Some((2, 1)),
            _ => None,
        };
        let Some((open, close)) = opener else {
            return;
        };
        self.structure.ranges.push(span);
        let source = token.text();
        let close = if source.len() >= open + close && closed(token.kind(), source) {
            close
        } else {
            0
        };
        if span.end - span.start > open + close {
            self.structure.ranges.push(Span {
                start: span.start + open,
                end: span.end - close,
            });
        }
        let foldable = matches!(token.kind(), COMMENT | CDATA)
            || (token.kind() == DOCTYPE && source.contains('['));
        if foldable && self.multiline(span) {
            self.structure.folds.push(span);
        }
    }
}

/// Whether markup ends with its closing delimiter.
fn closed(kind: devforge_syntax::SyntaxKind, source: &str) -> bool {
    match kind {
        COMMENT => source.ends_with("-->"),
        CDATA => source.ends_with("]]>"),
        PI => source.ends_with("?>"),
        _ => source.ends_with('>'),
    }
}

/// The name of a tag.
fn name_of(tag: &SyntaxNode) -> Option<SyntaxToken> {
    matches!(tag.kind(), START_TAG | EMPTY_TAG | END_TAG)
        .then(|| child_token(tag, NAME))
        .flatten()
}

fn child_token(node: &SyntaxNode, kind: devforge_syntax::SyntaxKind) -> Option<SyntaxToken> {
    node.children_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .find(|token| token.kind() == kind)
}

/// `span` without the white space at its ends.
fn trimmed(text: &str, span: Span) -> Span {
    let raw = &text[span.start..span.end];
    let start = span.start + (raw.len() - raw.trim_start().len());
    Span {
        start,
        end: start + raw.trim().len(),
    }
}

/// What the outline shows next to an element: its text when the element holds nothing else
/// and the text is short and on one line, else an attribute that names it.
fn detail(text: &str, element: &SyntaxNode) -> Option<String> {
    let content: Vec<_> = element.children_with_tokens().skip(1).collect();
    let only_text = content.iter().all(|child| {
        matches!(
            child.kind(),
            TEXT | ENTITY_REF | CHAR_REF | WHITESPACE | END_TAG
        )
    });
    let start = element.first_child().map(|tag| tag.text_range().end());
    let end = element
        .last_child()
        .filter(|c| c.kind() == END_TAG)
        .map(|tag| tag.text_range().start());
    if let (true, Some(start), Some(end)) = (only_text, start, end) {
        let inside = text[usize::from(start)..usize::from(end)].trim();
        if !inside.is_empty() && !inside.contains('\n') && inside.chars().count() <= DETAIL_MAX {
            return Some(inside.to_string());
        }
    }
    let tag = element.first_child()?;
    NAMING_ATTRIBUTES.iter().find_map(|wanted| {
        tag.children()
            .filter(|attribute| attribute.kind() == ATTRIBUTE)
            .find(|attribute| child_token(attribute, NAME).is_some_and(|n| n.text() == *wanted))
            .and_then(|attribute| child_token(&attribute, ATTR_VALUE))
            .filter(|value| value.text().len() >= 2)
            .map(|value| format!("{wanted}={}", value.text()))
    })
}

pub mod check;
pub mod content;
pub mod format;
mod injection;
pub mod schema;
pub mod service;
pub mod tree;
pub use injection::{Injection, Injector, injections};

mod problems;
use problems::problems;

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;

/// The offset as a byte index.
fn at(offset: TextSize) -> usize {
    offset.into()
}
